//! The window: which panels there are, and what happens when.

use crate::chat::{Chat, Topic, Wish, count};
use crate::details;
use crate::gpu::Renderer;
use crate::plan_view::{PlanView, thumbnail, waiting_rooms};
use crate::project::{self, Design, Entry, House, Opened, Project};
use crate::reveal::{Phase, Reveal};
use crate::settings::SettingsPage;
use crate::theme;
use crate::view3d::View3d;
use crate::worker::{Done, Finished, Job, OnScreen, Run};
use eframe::egui::{
    self, Align, Align2, Area, Button, CentralPanel, Context, CornerRadius, FontId, Frame, Id, Key, KeyboardShortcut,
    Layout, Margin, Modal, Modifiers, Order, Panel, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, ViewportCommand,
    vec2,
};
use hrst_agent::Session;
use hrst_doc::Program;
use hrst_solve::{Config, solve};
use std::path::PathBuf;
use std::time::Duration;

/// Height of the row at the top of the window.
const TOP: f32 = 46.0;
/// Seconds between two times that the project is kept on disk.
const KEEP_EVERY: f64 = 2.0;
const SEED: u64 = 1;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    View,
    Plan,
    Settings,
}

/// What to do right after the start.
#[derive(Default)]
pub struct Start {
    pub open: Option<PathBuf>,
    /// The rest is for trying out the window without hands.
    pub example: bool,
    pub say: Option<String>,
    pub tab: Option<Tab>,
    /// The name of a room to click on.
    pub select: Option<String>,
    /// Save a picture of the window here once everything has settled, then close it.
    pub shot: Option<PathBuf>,
    /// Take that picture after this many seconds, settled or not.
    pub after: Option<f64>,
}

pub struct App {
    project: Project,
    session: Session,
    settings: SettingsPage,
    chat: Chat,
    view: View3d,
    plan: PlanView,
    tab: Tab,
    /// The room that was clicked on.
    selected: Option<usize>,
    /// Whether the panel on the right is open.
    details: bool,
    reveal: Option<Reveal>,

    run: Option<Run>,
    arranging: Option<Arranging>,
    exporting: Option<Job<Result<PathBuf, String>>>,

    notice: Option<Notice>,
    /// Waits for an answer about unsaved changes.
    pending: Option<Next>,
    /// What is on disk already: the number of changes, and what was on the screen.
    kept: (u64, Option<(usize, usize)>),
    kept_at: f64,
    title: String,
    start: Start,
    /// How many frames nothing has been going on.
    quiet: u32,
}

/// Something that would throw away what is in the window.
#[derive(Clone)]
enum Next {
    New,
    /// Without a path, ask for one.
    Open(Option<PathBuf>),
}

/// The solver at work without the AI.
struct Arranging {
    /// The house that gets more layouts. `None` makes a new house.
    house: Option<usize>,
    request: String,
    program: Program,
    seed: u64,
    job: Job<Result<Vec<hrst_solve::Layout>, Vec<String>>>,
}

struct Notice {
    text: String,
    good: bool,
    until: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Export {
    Model,
    Picture,
    PlanSvg,
    PlanPng,
}

fn config(seed: u64) -> Config {
    Config { seed, trace: 48, ..Config::default() }
}

impl App {
    pub fn new(cc: &eframe::CreationContext, start: Start) -> Result<App, String> {
        theme::apply(&cc.egui_ctx);
        let gpu = cc.wgpu_render_state.clone().ok_or("no graphics card was found")?;
        let project = Project::reopen().unwrap_or_default();
        let mut app = App {
            session: Session::resume(project.requests()),
            settings: SettingsPage::load(),
            chat: Chat::default(),
            view: View3d::new(Renderer::new(gpu)),
            plan: PlanView::new(),
            tab: start.tab.unwrap_or(Tab::View),
            selected: None,
            details: true,
            reveal: None,
            run: None,
            arranging: None,
            exporting: None,
            notice: None,
            pending: None,
            kept: (project.changes, project.shown),
            kept_at: 0.0,
            title: String::new(),
            quiet: 0,
            project,
            start,
        };
        if app.project.chat.is_empty() {
            app.chat.suggest("");
        }
        Ok(app)
    }

    fn tell(&mut self, now: f64, text: impl Into<String>) {
        self.notice = Some(Notice { text: text.into(), good: true, until: now + 5.0 });
    }

    fn warn(&mut self, now: f64, text: impl Into<String>) {
        self.notice = Some(Notice { text: text.into(), good: false, until: now + 10.0 });
    }

    // ------------------------------------------------------------ the project

    /// Starts over with another project.
    fn replace(&mut self, project: Project) {
        (self.run, self.arranging, self.reveal, self.selected) = (None, None, None, None);
        self.session = Session::resume(project.requests());
        self.project = project;
        // Not on disk yet, whatever the numbers say.
        self.kept.0 = u64::MAX;
        self.look();
    }

    /// Does something that replaces the project, after asking about unsaved changes.
    fn go(&mut self, next: Next, ctx: &Context, frame: &eframe::Frame) {
        if self.project.unsaved && !self.project.chat.is_empty() {
            self.pending = Some(next);
        } else {
            self.go_on(next, ctx, frame);
        }
    }

    fn go_on(&mut self, next: Next, ctx: &Context, frame: &eframe::Frame) {
        let now = ctx.input(|i| i.time);
        let path = match next {
            Next::New => {
                self.replace(Project::default());
                return self.chat.suggest("");
            }
            Next::Open(Some(path)) => path,
            Next::Open(None) => {
                let dialog = rfd::FileDialog::new().set_parent(frame).add_filter("Hrst files", &["hrst", "json"]);
                let Some(path) = dialog.pick_file() else { return };
                path
            }
        };
        match project::open(&path) {
            Ok(Opened::Project(project)) => self.replace(project),
            Ok(Opened::Program(program)) => {
                self.replace(Project::default());
                let name = path.file_stem().map_or("a file".into(), |s| s.to_string_lossy().into_owned());
                self.arrange(ctx, None, format!("Opened {name}"), *program, SEED);
            }
            Err(e) => self.warn(now, e),
        }
    }

    /// Returns false if the project was not saved after all.
    fn save(&mut self, elsewhere: bool, now: f64, frame: &eframe::Frame) -> bool {
        let path = match &self.project.path {
            Some(path) if !elsewhere => path.clone(),
            _ => {
                let dialog = rfd::FileDialog::new().set_parent(frame).add_filter("Hrst project", &["hrst"]);
                let Some(path) = dialog.set_file_name(self.file_name("hrst")).save_file() else { return false };
                path
            }
        };
        match self.project.save(&path) {
            Ok(()) => self.tell(now, format!("Saved {}", path.display())),
            Err(e) => {
                self.warn(now, e);
                return false;
            }
        }
        true
    }

    fn file_name(&self, ending: &str) -> String {
        let name = if self.project.path.is_some() { self.project.name() } else { "My house".into() };
        format!("{name}.{ending}")
    }

    fn export(&mut self, what: Export, ctx: &Context, frame: &eframe::Frame) {
        let Some(design) = self.project.design() else { return };
        let (kind, ending) = match what {
            Export::Model => ("3D model", "glb"),
            Export::Picture | Export::PlanPng => ("Picture", "png"),
            Export::PlanSvg => ("Drawing", "svg"),
        };
        let dialog = rfd::FileDialog::new().set_parent(frame).add_filter(kind, &[ending]);
        let Some(path) = dialog.set_file_name(self.file_name(ending)).save_file() else { return };
        // The graphics card belongs to this thread; the rest can happen elsewhere.
        let picture = match what {
            Export::Picture => match self.view.export(design) {
                Ok(picture) => Some(picture),
                Err(e) => return self.warn(ctx.input(|i| i.time), e),
            },
            _ => None,
        };
        let building = design.building.clone();
        self.exporting = Some(Job::start(ctx, move || {
            let bytes = match (what, picture) {
                (_, Some(([width, height], pixels))) => hrst_render::encode_png(width, height, &pixels)?,
                (Export::Model, _) => hrst_geom::to_glb(&hrst_geom::build(&building)?),
                (Export::PlanSvg, _) => hrst_render::plan_svg(&building, 0).into_bytes(),
                _ => hrst_render::plan_png(&building, 0)?,
            };
            project::write(&path, &bytes)?;
            Ok(path)
        }));
    }

    /// Keeps the project on disk, so that nothing is lost even in a crash.
    fn keep(&mut self, ctx: &Context, now: f64) {
        let state = (self.project.changes, self.project.shown);
        if state == self.kept {
            return;
        }
        let wait = self.kept_at + KEEP_EVERY - now;
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        (self.kept, self.kept_at) = (state, now);
        if let Err(e) = self.project.keep() {
            self.warn(now, e);
        }
    }

    // ---------------------------------------------------------- making houses

    fn send(&mut self, ctx: &Context, text: String) {
        let Some(settings) = self.settings.now().cloned() else {
            self.tab = Tab::Settings;
            return self.chat.suggest(&text);
        };
        let screen = self.project.house().zip(self.project.design()).map(|(house, design)| OnScreen {
            program: house.program.clone(),
            building: design.building.clone(),
            selected: self.selected,
        });
        self.project.say(Entry::Client(text.clone()));
        self.run = Some(Run::start(ctx, settings, self.session.clone(), text, screen, config(SEED)));
    }

    /// Stops the AI. The message goes back into the box, as if it was never sent.
    fn stop(&mut self) {
        if let Some(run) = self.run.take() {
            self.project.take_back();
            self.chat.suggest(&run.text);
        }
    }

    fn finish(&mut self, run: Run, result: Result<Done, String>, now: f64) {
        let done = match result {
            Ok(done) => done,
            Err(e) => {
                self.project.say(Entry::Trouble(e));
                // So that it can be sent again once the trouble is over.
                return self.chat.suggest(&run.text);
            }
        };
        self.session = done.session;
        let (request, story) = (run.text.clone(), run.story.clone());
        let house = |program, designs| House { request, program, designs, seed: SEED, story };
        match done.result {
            Finished::Said(text) => self.project.say(Entry::Answer(text)),
            Finished::Impossible(reason) => {
                self.project.say(Entry::Trouble(format!("This does not work as described. {reason}")));
            }
            Finished::Nothing(problems) => {
                let why = problems.join("; ");
                self.project.say(Entry::Trouble(format!("No house came out of this. The last attempt failed: {why}")));
            }
            Finished::House { program, designs } => {
                if !run.words.trim().is_empty() {
                    self.project.say(Entry::Answer(run.words.trim().into()));
                }
                self.show_new(house(program, designs), now);
            }
            Finished::Closest { program, design, problems } => {
                self.show_new(house(program, vec![*design]), now);
                let why = problems.join("; ");
                self.project.say(Entry::Trouble(format!("This is the closest one I found. Still wrong: {why}")));
            }
        }
    }

    fn show_new(&mut self, house: House, now: f64) {
        let Some(best) = house.designs.first() else { return };
        self.reveal = Some(Reveal::new(now, best.trace.len() < 2));
        self.selected = None;
        self.project.add(house);
        self.look();
    }

    /// Lays out a program without the AI: a new house, or more layouts for an old one.
    fn arrange(&mut self, ctx: &Context, house: Option<usize>, request: String, program: Program, seed: u64) {
        let copy = program.clone();
        let job = Job::start(ctx, move || solve(&copy, &config(seed)));
        self.arranging = Some(Arranging { house, request, program, seed, job });
    }

    fn arranged(&mut self, a: Arranging, result: Result<Vec<hrst_solve::Layout>, String>, now: f64) {
        let layouts = match result {
            Ok(layouts) => layouts,
            Err(e) => return self.warn(now, format!("This cannot be laid out: {e}")),
        };
        match a.house {
            None => {
                let designs = layouts.into_iter().map(Design::from).collect();
                let house = House { request: a.request, program: a.program, designs, seed: a.seed, story: vec![] };
                self.show_new(house, now);
            }
            Some(house) => {
                let good = layouts.into_iter().filter(|l| l.report.passed()).collect();
                match self.project.add_layouts(house, a.seed, good) {
                    0 => self.tell(now, "Nothing new this time. Try once more."),
                    n => self.tell(now, format!("{} added", count(n, "layout"))),
                }
            }
        }
    }

    /// Takes in what other threads have finished.
    fn collect(&mut self, now: f64) {
        if let Some(result) = self.run.as_mut().and_then(Run::poll)
            && let Some(run) = self.run.take()
        {
            self.finish(run, result, now);
        }
        if let Some(result) = self.arranging.as_ref().and_then(|a| a.job.poll())
            && let Some(arranging) = self.arranging.take()
        {
            self.arranged(arranging, result.and_then(|r| r.map_err(|problems| problems.join("; "))), now);
        }
        if let Some(result) = self.exporting.as_ref().and_then(Job::poll) {
            self.exporting = None;
            match result.flatten() {
                Ok(path) => self.tell(now, format!("Saved {}", path.display())),
                Err(e) => self.warn(now, e),
            }
        }
    }

    /// Leaves the settings, if they are open.
    fn look(&mut self) {
        if self.tab == Tab::Settings {
            self.tab = Tab::View;
        }
    }

    /// Shows another house or another layout.
    fn switch(&mut self, to: (usize, usize)) {
        self.look();
        if self.project.shown == Some(to) {
            return;
        }
        // Rooms keep their numbers in all layouts of one house, but not between houses.
        if self.project.shown.is_none_or(|(house, _)| house != to.0) {
            self.selected = None;
        }
        self.project.shown = Some(to);
        self.reveal = None;
    }

    // ------------------------------------------------------------- the window

    fn shortcuts(&mut self, ctx: &Context, now: f64, frame: &eframe::Frame) {
        if self.pending.is_some() {
            return;
        }
        let hit = |modifiers, key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key)));
        // The longer one first, or the shorter one would take it.
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
            self.save(true, now, frame);
        } else if hit(Modifiers::COMMAND, Key::S) {
            self.save(false, now, frame);
        } else if hit(Modifiers::COMMAND, Key::O) {
            self.go(Next::Open(None), ctx, frame);
        } else if hit(Modifiers::COMMAND, Key::N) {
            self.go(Next::New, ctx, frame);
        } else if !ctx.egui_wants_keyboard_input() && hit(Modifiers::NONE, Key::Escape) {
            self.selected = None;
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|file| file.path().to_path_buf()));
        if let Some(path) = dropped {
            self.go(Next::Open(Some(path)), ctx, frame);
        }
    }

    fn file_menu(&mut self, ui: &mut Ui, now: f64, frame: &eframe::Frame) {
        let key = |ui: &Ui, modifiers, key| ui.ctx().format_shortcut(&KeyboardShortcut::new(modifiers, key));
        let ctx = ui.ctx().clone();
        ui.menu_button("File", |ui| {
            ui.set_min_width(210.0);
            let item = |text: &'static str, shortcut: String| Button::new(text).shortcut_text(shortcut);
            if ui.add(item("New", key(ui, Modifiers::COMMAND, Key::N))).clicked() {
                self.go(Next::New, &ctx, frame);
            }
            if ui.add(item("Open...", key(ui, Modifiers::COMMAND, Key::O))).clicked() {
                self.go(Next::Open(None), &ctx, frame);
            }
            ui.separator();
            if ui.add(item("Save", key(ui, Modifiers::COMMAND, Key::S))).clicked() {
                self.save(false, now, frame);
            }
            let shift = Modifiers::COMMAND | Modifiers::SHIFT;
            if ui.add(item("Save as...", key(ui, shift, Key::S))).clicked() {
                self.save(true, now, frame);
            }
            ui.separator();
            ui.add_enabled_ui(self.project.design().is_some() && self.exporting.is_none(), |ui| {
                ui.menu_button("Export", |ui| {
                    for (text, what) in [
                        ("3D model (.glb)...", Export::Model),
                        ("3D picture (.png)...", Export::Picture),
                        ("Floor plan (.svg)...", Export::PlanSvg),
                        ("Floor plan (.png)...", Export::PlanPng),
                    ] {
                        if ui.button(text).clicked() {
                            self.export(what, &ctx, frame);
                        }
                    }
                });
            });
        });
    }

    fn left(&mut self, ui: &mut Ui, now: f64, frame: &eframe::Frame) {
        let row = Frame::new().inner_margin(Margin::symmetric(12, 0));
        Panel::top("project").exact_size(TOP).frame(row).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                self.file_menu(ui, now, frame);
                let mark = if self.project.unsaved { " (not saved)" } else { "" };
                let name = theme::muted(format!("{}{mark}", self.project.name()));
                ui.add(egui::Label::new(name).truncate());
            });
        });
        let model = self.settings.now().map(|s| s.model.as_str());
        let topic =
            Topic { project: &self.project, run: self.run.as_ref(), model, busy: self.arranging.is_some() };
        let wish = self.chat.show(ui, &topic, &mut self.selected);
        let ctx = ui.ctx().clone();
        match wish {
            Some(Wish::Send(text)) => self.send(&ctx, text),
            Some(Wish::Stop) => self.stop(),
            Some(Wish::Show(house)) => self.switch((house, 0)),
            Some(Wish::Settings) => self.tab = Tab::Settings,
            Some(Wish::Example) => self.example(&ctx),
            None => {}
        }
    }

    fn example(&mut self, ctx: &Context) {
        if let Ok(program) = serde_json::from_str(include_str!("sample.json")) {
            self.arrange(ctx, None, "An example house".into(), program, SEED);
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            for (tab, name) in [(Tab::View, "3D view"), (Tab::Plan, "Floor plan"), (Tab::Settings, "Settings")] {
                if ui.add(Button::selectable(self.tab == tab, name)).clicked() {
                    self.tab = tab;
                }
            }
            let Some(design) = self.project.design() else { return };
            if self.tab == Tab::Settings {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.toggle_value(&mut self.details, "Details").on_hover_text("Sizes, checks and assumptions");
                ui.separator();
                match self.tab {
                    Tab::View => self.view.tools(ui, design),
                    _ => self.plan.tools(ui, design),
                }
            });
        });
    }

    /// The layouts of this house, side by side.
    fn layouts(&mut self, ui: &mut Ui, now: f64) {
        let (Some(house), Some((h, current))) = (self.project.house(), self.project.shown) else { return };
        let (mut wanted, mut more, mut replay) = (None, false, false);
        let can_replay = self.project.design().is_some_and(|d| d.trace.len() > 1);
        ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                for (i, design) in house.designs.iter().enumerate() {
                    if card(ui, i, design, i == current) {
                        wanted = Some((h, i));
                    }
                }
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.add_space(20.0);
                    let busy = self.arranging.is_some();
                    let label = if busy { "Arranging..." } else { "More layouts" };
                    let help = "Look for other ways to lay out the same rooms. This does not use the AI.";
                    more = ui.add_enabled(!busy, Button::new(label)).on_hover_text(help).clicked();
                    let help = "Watch how this layout was found";
                    replay = ui.add_enabled(can_replay, Button::new("Replay")).on_hover_text(help).clicked();
                });
            });
        });
        if more {
            let (program, seed) = (house.program.clone(), house.seed + 1);
            self.arrange(ui.ctx(), Some(h), String::new(), program, seed);
        }
        if let Some(to) = wanted {
            self.switch(to);
        }
        if replay {
            self.reveal = Some(Reveal::new(now, false));
        }
    }

    fn middle(&mut self, ui: &mut Ui, now: f64) {
        let phase = self.reveal.as_ref().map_or(Phase::Done, |r| r.phase(now));
        if phase == Phase::Done {
            self.reveal = None;
        } else {
            ui.ctx().request_repaint();
        }
        let Some(design) = self.project.design() else { return self.nothing_yet(ui) };
        match self.tab {
            Tab::View => self.view.show(ui, design, phase, &mut self.selected),
            _ => self.plan.show(ui, design, phase, &mut self.selected),
        }
    }

    fn nothing_yet(&self, ui: &Ui) {
        let area = ui.available_rect_before_wrap();
        if let Some(run) = self.run.as_ref().filter(|run| !run.rooms.is_empty()) {
            let space = Rect::from_center_size(area.center(), vec2(area.width() * 0.7, area.height() * 0.6));
            return waiting_rooms(ui.painter(), space, &run.rooms);
        }
        let busy = self.run.is_some() || self.arranging.is_some();
        let text = if busy { "Your house is on its way" } else { "Your house will appear here" };
        ui.painter().text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), theme::MUTED);
    }

    /// Asks what to do with unsaved changes.
    fn question(&mut self, ctx: &Context, now: f64, frame: &eframe::Frame) {
        let Some(next) = self.pending.clone() else { return };
        let answer = Modal::new(Id::unique("unsaved")).show(ctx, |ui| {
            let mut answer = None;
            ui.set_width(330.0);
            ui.heading("Save this project first?");
            ui.label(theme::muted("It has changes that are not in a file yet."));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(theme::primary("Save")).clicked() {
                    answer = Some(true);
                }
                if ui.button("Don't save").clicked() {
                    answer = Some(false);
                }
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
            });
            answer
        });
        match answer.inner {
            Some(save) => {
                if !save || self.save(false, now, frame) {
                    self.pending = None;
                    self.go_on(next, ctx, frame);
                }
            }
            None if answer.should_close() => self.pending = None,
            None => {}
        }
    }

    /// Short news at the bottom of the window.
    fn news(&mut self, ctx: &Context, now: f64) {
        let Some(notice) = self.notice.as_ref().filter(|n| n.until > now) else {
            self.notice = None;
            return;
        };
        let edge = if notice.good { theme::EDGE } else { theme::BAD };
        let area = Area::new(Id::unique("news")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0));
        area.order(Order::Foreground).interactable(false).show(ctx, |ui| {
            theme::card().stroke(Stroke::new(1.0, edge)).show(ui, |ui| {
                ui.set_max_width(560.0);
                ui.label(&notice.text);
            });
        });
        ctx.request_repaint_after(Duration::from_secs_f64(notice.until - now));
    }

    // ------------------------------------------------------ trying it out

    /// Does what was asked for on the command line.
    fn begin(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if let Some(path) = self.start.open.take() {
            self.go(Next::Open(Some(path)), ctx, frame);
        }
        if std::mem::take(&mut self.start.example) {
            self.example(ctx);
        }
        if let Some(text) = self.start.say.take() {
            self.send(ctx, text);
        }
        let busy = self.run.is_some() || self.arranging.is_some() || self.reveal.is_some();
        if busy {
            self.quiet = 0;
        } else if let Some(house) = self.project.house().filter(|_| self.start.select.is_some()) {
            self.selected = self.start.select.take().and_then(|name| house.program.room_index(&name));
        }
        let Some(path) = &self.start.shot else { return };
        ctx.request_repaint();
        self.quiet += 1;
        let ready = match self.start.after {
            Some(seconds) => ctx.input(|i| i.time) > seconds,
            // Some things fade in, so give them a moment.
            None => !busy && self.quiet > 40,
        };
        if ready {
            let (path, window) = (path.clone(), ctx.clone());
            self.start.shot = None;
            ctx.request_screenshot(move |image| {
                let pixels: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
                let png = hrst_render::encode_png(image.resolution()[0] as u32, image.resolution()[1] as u32, &pixels);
                if let Err(e) = png.and_then(|png| project::write(&path, &png)) {
                    eprintln!("{e}");
                }
                window.send_viewport_cmd(ViewportCommand::Close);
            });
        }
    }
}

/// One layout in the strip. Returns true when it was clicked.
fn card(ui: &mut Ui, i: usize, design: &Design, current: bool) -> bool {
    let (rect, hit) = ui.allocate_exact_size(vec2(124.0, 104.0), Sense::click());
    let painter = ui.painter_at(rect.expand(1.0));
    let fill = if hit.hovered() || current { theme::RAISED } else { theme::PANEL };
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    let edge = if current { Stroke::new(1.5, theme::ACCENT) } else { Stroke::new(1.0, theme::EDGE) };
    painter.rect_stroke(rect, CornerRadius::same(8), edge, StrokeKind::Inside);
    let plan = Rect::from_min_max(rect.min + vec2(8.0, 8.0), rect.max - vec2(8.0, 26.0));
    thumbnail(&painter, plan, &design.plan);

    let failed = design.report.failures().count();
    let (text, color) = match failed {
        0 => (format!("Layout {}", i + 1), if current { theme::TEXT } else { theme::MUTED }),
        n => (format!("Layout {}, {n} wrong", i + 1), theme::BAD),
    };
    let below = rect.center_bottom() - vec2(0.0, 13.0);
    painter.text(below, Align2::CENTER_CENTER, text, FontId::proportional(12.5), color);

    let size = design.building.storeys[0].bounds();
    let metres = |mm: i32| mm as f32 / 1000.0;
    let hint = format!(
        "{:.1} × {:.1} m outside, {}",
        metres(size.x1 - size.x0),
        metres(size.y1 - size.y0),
        if failed == 0 { "every check passes".into() } else { format!("{} fail", count(failed, "check")) }
    );
    hit.on_hover_text(hint).clicked()
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        self.begin(&ctx, frame);
        self.collect(now);
        self.shortcuts(&ctx, now, frame);

        let plain = Frame::new().fill(theme::PANEL);
        let left = Panel::left("chat").default_size(370.0).min_size(300.0).max_size(560.0).frame(plain);
        left.show(ui, |ui| self.left(ui, now, frame));
        let row = plain.inner_margin(Margin::symmetric(12, 0));
        Panel::top("tabs").exact_size(TOP).frame(row).show(ui, |ui| self.tabs(ui));

        if self.tab == Tab::Settings {
            let changed = CentralPanel::default().frame(plain).show(ui, |ui| self.settings.show(ui)).inner;
            if changed {
                // Another model does not know what was said, so tell it.
                self.stop();
                self.session = Session::resume(self.project.requests());
            }
        } else {
            if self.project.design().is_some() {
                let around = plain.inner_margin(Margin { left: 14, right: 6, top: 12, bottom: 0 });
                let right = Panel::right("details").default_size(270.0).min_size(230.0).max_size(420.0).frame(around);
                let mut open = self.details;
                right.show_collapsible(ui, &mut open, |ui| details::show(ui, &self.project, &mut self.selected));
                self.details = open;
                let row = plain.inner_margin(Margin::symmetric(12, 0));
                Panel::bottom("layouts").exact_size(124.0).frame(row).show(ui, |ui| self.layouts(ui, now));
            }
            let dark = Frame::new().fill(theme::BACK);
            CentralPanel::default().frame(dark).show(ui, |ui| self.middle(ui, now));
        }

        self.question(&ctx, now, frame);
        self.news(&ctx, now);
        self.keep(&ctx, now);
        let mark = if self.project.unsaved { "*" } else { "" };
        let title = format!("{}{mark} - Hrst", self.project.name());
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn on_exit(&mut self) {
        if (self.project.changes, self.project.shown) != self.kept {
            // There is no window left to complain in.
            let _ = self.project.keep();
        }
    }
}
