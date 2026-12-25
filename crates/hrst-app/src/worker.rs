//! Work that takes longer than a blink, on threads of its own. The window
//! stays responsive and picks up results when they are ready.

use crate::project::Design;
use eframe::egui::Context;
use hrst_agent::{Client, Event, Outcome, Screen, Session, Settings, Usage, rooms_so_far};
use hrst_doc::{Building, Program, RoomSpec};
use hrst_solve::Config;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Wakes the window when a thread ends, even if it ends in a crash.
struct Wake(Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

const CRASHED: &str = "Something went wrong inside Hrst. Your project is safe; please try again.";

/// One piece of work with one result.
pub struct Job<T>(Receiver<T>);

impl<T: Send + 'static> Job<T> {
    pub fn start(ctx: &Context, work: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        let (tell, told) = mpsc::channel();
        let wake = Wake(ctx.clone());
        std::thread::spawn(move || {
            // The channel closes before the window wakes up, so it sees the end.
            let (_wake, tell) = (wake, tell);
            let _ = tell.send(work());
        });
        Job(told)
    }

    /// The result, once it is there.
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.0.try_recv() {
            Ok(result) => Some(Ok(result)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(CRASHED.into())),
        }
    }
}

/// A message on its way to the AI, and everything that has come of it so far.
pub struct Run {
    pub text: String,
    pub stage: Stage,
    pub started: Instant,
    /// The end of the model's reasoning.
    pub thinking: String,
    pub words: String,
    pub rooms: Vec<RoomSpec>,
    /// What was tried and why it was not good enough.
    pub story: Vec<String>,
    told: Receiver<Step>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    Waiting,
    Thinking,
    Writing,
    Arranging,
}

enum Step {
    Asking(usize),
    Thinking(String),
    Words(String),
    Rooms(Vec<RoomSpec>),
    Arranging(usize),
    Rejected(Vec<String>),
    Done(Box<Result<Done, String>>),
}

pub struct Done {
    /// The conversation, now including this message.
    pub session: Session,
    pub result: Finished,
    pub usage: Usage,
}

pub enum Finished {
    House { program: Program, designs: Vec<Design> },
    /// The closest attempt, which does not pass every check.
    Closest { program: Program, design: Box<Design>, problems: Vec<String> },
    Said(String),
    Impossible(String),
    Nothing(Vec<String>),
}

/// What is on the screen, copied so that it can go to another thread.
pub struct OnScreen {
    pub program: Program,
    pub building: Building,
    pub selected: Option<usize>,
}

/// How much of the model's reasoning to keep on the screen.
const REASONING: usize = 600;

impl Run {
    /// Sends a message. Dropping the `Run` stops it.
    pub fn start(
        ctx: &Context,
        settings: Settings,
        mut session: Session,
        text: String,
        screen: Option<OnScreen>,
        config: Config,
    ) -> Run {
        let (tell, told) = mpsc::channel();
        let (wake, message) = (Wake(ctx.clone()), text.clone());
        std::thread::spawn(move || {
            let (wake, tell) = (wake, tell);
            let send = |step: Step| {
                // Nobody listens any more once the run is dropped.
                let heard = tell.send(step).is_ok();
                wake.0.request_repaint();
                heard
            };
            let client = Client::new(settings);
            let screen = screen.as_ref().map(|s| Screen {
                program: &s.program,
                building: &s.building,
                selected: s.selected,
            });
            let mut rooms = 0;
            let outcome = session.send(&client, &message, screen, &config, &mut |event| match event {
                Event::Asking { attempt } => {
                    rooms = 0;
                    send(Step::Asking(attempt))
                }
                Event::Thinking(text) => send(Step::Thinking(text.into())),
                Event::Words(text) => send(Step::Words(text.into())),
                Event::Writing(program) => {
                    let found = rooms_so_far(program);
                    if found.len() == rooms {
                        return true;
                    }
                    rooms = found.len();
                    send(Step::Rooms(found))
                }
                Event::Solving { program } => send(Step::Arranging(program.rooms.len())),
                Event::Rejected { problems } => send(Step::Rejected(problems.to_vec())),
            });
            let done = outcome.map(|outcome| Done { usage: client.usage(), result: outcome.into(), session });
            send(Step::Done(Box::new(done)));
        });
        Run {
            text,
            stage: Stage::Waiting,
            started: Instant::now(),
            thinking: String::new(),
            words: String::new(),
            rooms: vec![],
            story: vec![],
            told,
        }
    }

    /// Takes in what has happened since the last time. Returns the end result, once.
    pub fn poll(&mut self) -> Option<Result<Done, String>> {
        loop {
            match self.told.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => return Some(Err(CRASHED.into())),
                Ok(Step::Asking(attempt)) => {
                    self.stage = Stage::Waiting;
                    if attempt > 1 {
                        self.words.clear();
                        self.rooms.clear();
                        self.story.push(format!("Attempt {attempt}"));
                    }
                }
                Ok(Step::Thinking(text)) => {
                    self.stage = Stage::Thinking;
                    self.thinking += &text;
                    // Only the end is shown, so drop the rest now and then.
                    if self.thinking.len() > 4 * REASONING {
                        let from = self.thinking.len() - REASONING;
                        let from = (from..).find(|&i| self.thinking.is_char_boundary(i)).unwrap_or(0);
                        self.thinking.drain(..from);
                    }
                }
                Ok(Step::Words(text)) => {
                    self.stage = Stage::Writing;
                    self.words += &text;
                }
                Ok(Step::Rooms(rooms)) => {
                    self.stage = Stage::Writing;
                    self.rooms = rooms;
                }
                Ok(Step::Arranging(count)) => {
                    self.stage = Stage::Arranging;
                    self.story.push(format!("Chose {count} rooms and arranged them"));
                }
                Ok(Step::Rejected(problems)) => self.story.push(format!("Not good enough: {}", problems.join("; "))),
                Ok(Step::Done(result)) => {
                    let seconds = self.started.elapsed().as_secs_f32();
                    let used = (*result).as_ref().map_or(Usage::default(), |done| done.usage);
                    let mut end = format!("Took {seconds:.0} seconds");
                    if used.tokens_in + used.tokens_out > 0 {
                        end += &format!(" and {} tokens", grouped(used.tokens_in + used.tokens_out));
                    }
                    self.story.push(end);
                    return Some(*result);
                }
            }
        }
    }

    pub fn seconds(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }

    /// While something is going on, look again this often for the clock and the pulse.
    pub fn keep_moving(ctx: &Context) {
        ctx.request_repaint_after(Duration::from_millis(80));
    }
}

/// 12345 as 12,345.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl From<Outcome> for Finished {
    fn from(outcome: Outcome) -> Finished {
        match outcome {
            Outcome::Designed { program, layouts, .. } => {
                Finished::House { program, designs: layouts.into_iter().map(Design::from).collect() }
            }
            Outcome::Said { text } => Finished::Said(text),
            Outcome::Conflict { reason } => Finished::Impossible(reason),
            Outcome::GaveUp { problems, closest: Some((program, layout)) } => {
                Finished::Closest { program, design: Box::new(layout.into()), problems }
            }
            Outcome::GaveUp { problems, closest: None } => Finished::Nothing(problems),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait<T: Send + 'static>(job: &Job<T>) -> Result<T, String> {
        loop {
            match job.poll() {
                Some(result) => return result,
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
    }

    #[test]
    fn a_job_hands_over_its_result_and_admits_a_crash() {
        let ctx = Context::default();
        assert_eq!(wait(&Job::start(&ctx, || 6 * 7)), Ok(42));
        let crash = Job::start(&ctx, || if true { panic!("on purpose") } else { 1 });
        assert_eq!(wait(&crash), Err(CRASHED.into()));
    }

    #[test]
    fn an_unreachable_server_is_reported() {
        let settings = Settings { base_url: "http://127.0.0.1:1/v1".into(), model: "m".into(), api_key: None };
        let session = Session::default();
        let mut run = Run::start(&Context::default(), settings, session, "a house".into(), None, Config::default());
        let result = loop {
            match run.poll() {
                Some(result) => break result,
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        assert!(result.is_err_and(|e| e.contains("could not reach")));
    }

    #[test]
    fn big_numbers_are_easy_to_read() {
        assert_eq!([7, 999, 1000, 1234567].map(grouped), ["7", "999", "1,000", "1,234,567"]);
    }
}
