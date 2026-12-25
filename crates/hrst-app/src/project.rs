//! A project: the houses made so far, the conversation, and the file it is kept in.

use hrst_doc::*;
use hrst_render::Mark;
use hrst_solve::{Layout, Report, check, check::Facts};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// One layout of a house, with everything worked out for showing it.
pub struct Design {
    /// Different for every design, so that views know when to redraw.
    pub id: u64,
    pub building: Building,
    pub report: Report,
    /// How the search found it. Empty for houses that came from a file.
    pub trace: Vec<Vec<Rect>>,
    pub plan: Vec<Mark>,
}

impl Design {
    fn new(building: Building, report: Report, trace: Vec<Vec<Rect>>) -> Design {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let plan = hrst_render::plan_marks(&building, 0);
        Design { id: NEXT.fetch_add(1, Ordering::Relaxed), building, report, trace, plan }
    }

    /// The report is made again rather than trusted, whatever the file says.
    fn opened(program: &Program, building: Building) -> Design {
        let report = check(program, &building);
        Design::new(building, report, vec![])
    }
}

impl From<Layout> for Design {
    fn from(l: Layout) -> Design {
        Design::new(l.building, l.report, l.trace)
    }
}

/// A house the client asked for, and the layouts found for it.
pub struct House {
    /// What the client wrote to get it.
    pub request: String,
    pub program: Program,
    pub designs: Vec<Design>,
    /// The seed used last, so that "more layouts" can move on from it.
    pub seed: u64,
    /// How the AI got there, in short lines.
    pub story: Vec<String>,
}

/// One item of the conversation.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", content = "content", rename_all = "snake_case")]
pub enum Entry {
    Client(String),
    Answer(String),
    /// An index into `Project::houses`.
    House(usize),
    /// Something went wrong, or cannot be done.
    Trouble(String),
}

#[derive(Default)]
pub struct Project {
    pub houses: Vec<House>,
    /// The house and the layout on the screen.
    pub shown: Option<(usize, usize)>,
    pub chat: Vec<Entry>,
    pub path: Option<PathBuf>,
    /// There is something in here that is not in the file yet.
    pub unsaved: bool,
    /// Grows with every change, so that others can notice one.
    pub changes: u64,
}

impl Project {
    pub fn house(&self) -> Option<&House> {
        self.houses.get(self.shown?.0)
    }

    pub fn design(&self) -> Option<&Design> {
        self.house()?.designs.get(self.shown?.1)
    }

    fn changed(&mut self) {
        self.unsaved = true;
        self.changes += 1;
    }

    pub fn say(&mut self, entry: Entry) {
        self.chat.push(entry);
        self.changed();
    }

    /// Takes back the client's last message, if nothing has come of it yet.
    pub fn take_back(&mut self) {
        if let Some(Entry::Client(_)) = self.chat.last() {
            self.chat.pop();
            self.changed();
        }
    }

    /// Adds a house and shows its first layout.
    pub fn add(&mut self, house: House) {
        self.houses.push(house);
        self.shown = Some((self.houses.len() - 1, 0));
        self.say(Entry::House(self.houses.len() - 1));
    }

    /// Adds layouts to a house, leaving out ones it already has. Returns how many were new.
    pub fn add_layouts(&mut self, house: usize, seed: u64, layouts: Vec<Layout>) -> usize {
        let Some(house) = self.houses.get_mut(house) else { return 0 };
        house.seed = seed;
        let before = house.designs.len();
        for layout in layouts {
            let same = |d: &Design| d.building.storeys[0].vertices == layout.building.storeys[0].vertices;
            if !house.designs.iter().any(same) {
                house.designs.push(layout.into());
            }
        }
        let new = house.designs.len() - before;
        self.changed();
        new
    }

    /// What the client has written so far, for telling a new model.
    pub fn requests(&self) -> Vec<String> {
        let written = self.chat.iter().filter_map(|e| match e {
            Entry::Client(text) => Some(text.clone()),
            _ => None,
        });
        let mut all: Vec<String> = written.collect();
        // A message that failed was probably sent again.
        all.dedup();
        all
    }

    pub fn name(&self) -> String {
        let stem = self.path.as_ref().and_then(|p| p.file_stem());
        stem.map_or("Untitled".into(), |s| s.to_string_lossy().into_owned())
    }
}

// ------------------------------------------------------------------ the file

const FORMAT: &str = "hrst-project";

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    shown: Option<(usize, usize)>,
    chat: Vec<Entry>,
    houses: Vec<SavedHouse>,
}

/// What the app keeps for itself between two uses.
#[derive(Serialize, Deserialize)]
struct Kept {
    path: Option<PathBuf>,
    unsaved: bool,
    project: File,
}

#[derive(Serialize, Deserialize)]
struct SavedHouse {
    request: String,
    program: Program,
    layouts: Vec<Building>,
    seed: u64,
    #[serde(default)]
    story: Vec<String>,
}

impl Project {
    fn to_file(&self) -> File {
        let houses = self.houses.iter().map(|h| SavedHouse {
            request: h.request.clone(),
            program: h.program.clone(),
            layouts: h.designs.iter().map(|d| d.building.clone()).collect(),
            seed: h.seed,
            story: h.story.clone(),
        });
        File {
            format: FORMAT.into(),
            version: 1,
            shown: self.shown,
            chat: self.chat.clone(),
            houses: houses.collect(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.to_file()).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Project, String> {
        Project::from_file(serde_json::from_str(text).map_err(|e| format!("this is not a Hrst project: {e}"))?)
    }

    fn from_file(file: File) -> Result<Project, String> {
        if file.format != FORMAT || file.version != 1 {
            return Err("this project was made by a newer version of Hrst".into());
        }
        let mut houses = vec![];
        for h in file.houses {
            for b in &h.layouts {
                b.sound()?;
            }
            if h.layouts.is_empty() {
                return Err("a house in this project has no layouts".into());
            }
            let designs = h.layouts.into_iter().map(|b| Design::opened(&h.program, b)).collect();
            houses.push(House { request: h.request, program: h.program, designs, seed: h.seed, story: h.story });
        }
        let exists = |&(house, layout): &(usize, usize)| houses.get(house).is_some_and(|h| layout < h.designs.len());
        let shown = file.shown.filter(exists).or(houses.len().checked_sub(1).map(|last| (last, 0)));
        let chat = file.chat.into_iter().filter(|e| !matches!(e, Entry::House(i) if *i >= houses.len())).collect();
        Ok(Project { shown, chat, houses, ..Project::default() })
    }

    /// Writes the project to a file, which it belongs to from then on.
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        write(path, self.to_json().as_bytes())?;
        self.path = Some(path.into());
        self.unsaved = false;
        self.changes += 1;
        Ok(())
    }

    /// Keeps everything for the next time the app is opened, saved or not.
    pub fn keep(&self) -> Result<(), String> {
        let kept = Kept { path: self.path.clone(), unsaved: self.unsaved, project: self.to_file() };
        write(&last_project(), serde_json::to_string(&kept).unwrap_or_default().as_bytes())
    }

    /// The project as it was when the app was last used.
    pub fn reopen() -> Option<Project> {
        let kept: Kept = serde_json::from_str(&std::fs::read_to_string(last_project()).ok()?).ok()?;
        let project = Project::from_file(kept.project).ok()?;
        Some(Project { path: kept.path, unsaved: kept.unsaved, ..project })
    }
}

/// Writes a file. The old one stays whole until the new one is complete.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("could not save {}: {e}", path.display());
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(fail)?;
    }
    let mut draft = path.as_os_str().to_owned();
    draft.push(".part");
    std::fs::write(&draft, bytes).map_err(fail)?;
    std::fs::rename(&draft, path).map_err(fail)
}

/// What a file turned out to hold.
pub enum Opened {
    Project(Project),
    /// A room program, which has to be laid out first.
    Program(Box<Program>),
}

/// Opens a project, a building or a room program.
pub fn open(path: &Path) -> Result<Opened, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("could not open {}: {e}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| "this file is not from Hrst")?;
    let wrong = |e: serde_json::Error| format!("this file is not right: {e}");
    let has = |key: &str| value.get(key).is_some();

    if has("format") {
        let mut project = Project::from_json(&text)?;
        project.path = Some(path.into());
        Ok(Opened::Project(project))
    } else if has("project") {
        // The app's own safety copy. It has to be saved somewhere else to be kept.
        let kept: Kept = serde_json::from_value(value).map_err(wrong)?;
        Ok(Opened::Project(Project { unsaved: true, ..Project::from_file(kept.project)? }))
    } else if has("storeys") {
        let building: Building = serde_json::from_value(value).map_err(wrong)?;
        building.sound()?;
        // The command line writes the program next to the building.
        let beside = std::fs::read_to_string(path.with_file_name("program.json")).ok();
        let program = beside
            .and_then(|text| serde_json::from_str::<Program>(&text).ok())
            .filter(|p| belongs(p, &building))
            .unwrap_or_else(|| guess_program(&building));
        let name = path.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
        let mut project = Project::default();
        let designs = vec![Design::opened(&program, building)];
        project.add(House { request: format!("Opened {name}"), program, designs, seed: 1, story: vec![] });
        project.unsaved = false;
        Ok(Opened::Project(project))
    } else if has("rooms") {
        Ok(Opened::Program(Box::new(serde_json::from_value(value).map_err(wrong)?)))
    } else {
        Err("this file is not from Hrst".into())
    }
}

fn belongs(p: &Program, b: &Building) -> bool {
    let rooms = &b.storeys[0].rooms;
    p.rooms.len() == rooms.len() && p.rooms.iter().zip(rooms).all(|(a, b)| a.name == b.name && a.kind == b.kind)
}

/// The simplest program that describes a building someone else made.
fn guess_program(b: &Building) -> Program {
    let s = &b.storeys[0];
    let facts = Facts::new(s);
    let metres = |mm: i32| mm as f32 / 1000.0;
    // A room that only opens into a bedroom belongs to that bedroom.
    let owner = |i: usize| {
        let closed = |i: usize| s.rooms[i].kind.rules().pass_through.is_none();
        let into: Vec<usize> = (0..s.rooms.len()).filter(|&j| facts.ways(i, j).next().is_some()).collect();
        match into[..] {
            [j] if closed(i) && closed(j) => Some(s.rooms[j].name.clone()),
            _ => None,
        }
    };
    let rooms = s.rooms.iter().enumerate().map(|(i, r)| RoomSpec {
        name: r.name.clone(),
        kind: r.kind,
        area_m2: (facts.area(i) * 10.0).round() as f32 / 10.0,
        side: None,
        private_to: owner(i),
    });
    Program {
        plot: PlotSpec {
            width_m: metres(b.plot.x1 - b.plot.x0),
            depth_m: metres(b.plot.y1 - b.plot.y0),
            setback_m: metres(b.setback),
        },
        street: b.street,
        rooms: rooms.collect(),
        links: vec![],
        assumptions: vec![],
        unsupported: vec![],
    }
}

/// Where Hrst keeps its own files on this computer. `HRST_DATA` puts them elsewhere.
pub fn data_folder() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(folder) = var("HRST_DATA") {
        return folder;
    }
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("Hrst")
}

fn last_project() -> PathBuf {
    data_folder().join("last.hrst")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hrst_solve::{Config, solve};

    fn sample() -> (Program, Vec<Layout>) {
        let program: Program = serde_json::from_str(include_str!("sample.json")).unwrap();
        // Less effort than the app takes, to keep the tests short.
        let quick = Config { restarts: 8, iterations: 20_000, trace: 10, ..Config::default() };
        let layouts = solve(&program, &quick).unwrap();
        (program, layouts)
    }

    fn project() -> Project {
        let (program, layouts) = sample();
        let mut p = Project::default();
        p.chat.push(Entry::Client("A small house".into()));
        let designs = layouts.into_iter().map(Design::from).collect();
        p.add(House { request: "A small house".into(), program, designs, seed: 1, story: vec!["One try".into()] });
        p.chat.push(Entry::Trouble("No gardens".into()));
        p
    }

    #[test]
    fn a_saved_project_comes_back_the_same() {
        let a = project();
        let b = Project::from_json(&a.to_json()).unwrap();
        assert_eq!((a.chat.clone(), a.shown), (b.chat.clone(), b.shown));
        assert_eq!(a.to_json(), b.to_json());
        // The checks were made again, and agree.
        let passed = |p: &Project| p.houses[0].designs.iter().map(|d| d.report.passed()).collect::<Vec<_>>();
        assert!(passed(&a).iter().all(|ok| *ok) && passed(&a) == passed(&b));
        assert_eq!(b.requests(), ["A small house"]);
    }

    #[test]
    fn a_file_cannot_claim_that_checks_pass() {
        let mut a = project();
        a.houses[0].designs[0].building.storeys[0].openings.clear();
        let b = Project::from_json(&a.to_json()).unwrap();
        assert!(!b.houses[0].designs[0].report.passed());
    }

    #[test]
    fn broken_projects_are_refused_and_strays_dropped() {
        let mut a = project();
        a.chat.push(Entry::House(7));
        a.shown = Some((3, 0));
        let b = Project::from_json(&a.to_json()).unwrap();
        assert_eq!((b.shown, b.chat.len()), (Some((0, 0)), 3));
        a.houses[0].designs[0].building.storeys[0].walls[0].a = 9999;
        assert!(Project::from_json(&a.to_json()).is_err());
        assert!(Project::from_json("{}").is_err());
    }

    #[test]
    fn opens_every_kind_of_file() {
        let folder = std::env::temp_dir().join(format!("hrst-test-{}", std::process::id()));
        let mut a = project();
        let write = |name: &str, text: String| {
            write(&folder.join(name), text.as_bytes()).unwrap();
            folder.join(name)
        };
        a.save(&folder.join("a.hrst")).unwrap();
        assert!(!a.unsaved && a.path.is_some());
        let Ok(Opened::Project(p)) = open(&folder.join("a.hrst")) else { panic!() };
        assert_eq!((p.name().as_str(), p.houses.len(), p.unsaved), ("a", 1, false));

        let kept = Kept { path: a.path.clone(), unsaved: false, project: a.to_file() };
        let Ok(Opened::Project(p)) = open(&write("last.hrst", serde_json::to_string(&kept).unwrap())) else { panic!() };
        assert_eq!((p.path, p.houses.len(), p.unsaved), (None, 1, true));

        let building = write("b.json", serde_json::to_string(&a.houses[0].designs[0].building).unwrap());
        // Alone, the building is described by its own rooms, so every check passes.
        let Ok(Opened::Project(p)) = open(&building) else { panic!() };
        assert!(p.design().unwrap().report.passed() && p.house().unwrap().program.links.is_empty());
        // With its program beside it, that one is used.
        let program = write("program.json", serde_json::to_string(&a.houses[0].program).unwrap());
        let Ok(Opened::Project(p)) = open(&building) else { panic!() };
        assert_eq!(p.house().unwrap().program.links.len(), a.houses[0].program.links.len());

        assert!(matches!(open(&program), Ok(Opened::Program(_))));
        assert!(open(&write("c.json", "[1, 2]".into())).is_err());
        assert!(open(&folder.join("none.json")).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_message_can_be_taken_back_until_it_is_answered() {
        let mut p = Project::default();
        p.say(Entry::Client("One".into()));
        p.take_back();
        assert!(p.chat.is_empty() && p.unsaved);
        p.say(Entry::Client("Two".into()));
        p.say(Entry::Client("Two".into()));
        p.say(Entry::Answer("Yes".into()));
        p.take_back();
        assert_eq!((p.chat.len(), p.requests()), (3, vec!["Two".to_string()]));
    }

    #[test]
    fn the_same_layout_is_not_added_twice() {
        let mut p = project();
        let before = p.houses[0].designs.len();
        assert_eq!(p.add_layouts(0, 1, sample().1), 0);
        assert_eq!((p.houses[0].designs.len(), p.add_layouts(5, 1, vec![])), (before, 0));
    }
}
