//! Layout search.
//!
//! A layout is a *slicing tree*: the footprint is cut in two, each part is cut
//! again, and so on until every leaf is a room. Any tree gives rooms that fill
//! the footprint exactly, with no overlaps and no gaps, so the search only has
//! to worry about whether the arrangement is a good one.

use crate::{EXTERIOR, INTERIOR, check::Report, check::check, openings};
use hrst_doc::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Shared wall needed for a door / for a wide opening (mm, on centrelines).
pub(crate) const DOOR_WALL: i32 = 1120;
pub(crate) const PASSAGE_WALL: i32 = 1600;
/// Cuts land on this grid (mm).
const GRID: i32 = 50;

#[derive(Clone, Debug)]
pub struct Config {
    pub seed: u64,
    /// Independent searches from different random starts.
    pub restarts: usize,
    /// Moves tried per search.
    pub iterations: usize,
    /// How many different layouts to return at most.
    pub options: usize,
    /// Moments to keep from the search that found each layout. 0 for none.
    pub trace: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config { seed: 1, restarts: 32, iterations: 40_000, options: 3, trace: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub building: Building,
    pub report: Report,
    /// Lower is better. Only comparable within one program.
    pub cost: f32,
    /// How the search got here: every room's place on the plot, moment by
    /// moment. The last one is this layout. Empty unless asked for.
    pub trace: Vec<Vec<Rect>>,
}

/// Finds up to `cfg.options` clearly different layouts, best first.
///
/// If nothing passes every check, returns the single closest attempt; look at
/// its `report`. `Err` means the program itself makes no sense.
pub fn solve(program: &Program, cfg: &Config) -> Result<Vec<Layout>, Vec<String>> {
    let mut errors = program.validate();
    if errors.is_empty() {
        errors = too_wide(program);
        let (rooms, space) = (rooms_total(program), usable_space(program));
        // Rooms may come out a little smaller than asked, but not this much.
        if rooms * 0.9 > space {
            errors.push(format!("impossible: {}", over_budget(rooms, space)));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let problem = Problem::new(program);
    let mut best_failure: Option<(Layout, Search)> = None;
    // A second, longer round only for programs that defeat the first one.
    for round in 0..2u64 {
        let iterations = cfg.iterations * if round == 0 { 1 } else { 5 };
        let seed = cfg.seed.wrapping_add(round << 32);
        let mut found = run_parallel(&problem, seed, cfg.restarts, iterations);
        found.sort_by(|a, b| a.1.total_cmp(&b.1));

        let mut picked: Vec<(Layout, Vec<bool>)> = vec![];
        for (search, cost, state) in found {
            let rects = problem.rects(&state);
            if rects.iter().any(|r| r.x1 - r.x0 < 600 || r.y1 - r.y0 < 600) {
                continue;
            }
            let signature = adjacency(&rects);
            let is_new = picked
                .iter()
                .all(|(_, s)| s.iter().zip(&signature).filter(|(a, b)| a != b).count() >= 3);
            if !is_new {
                continue;
            }
            let building = openings::build(program, &problem, &rects);
            let report = check(program, &building);
            let mut layout = Layout { building, report, cost, trace: vec![] };
            if layout.report.passed() {
                layout.trace = search.replay(&problem, cfg.trace, &layout.building.plot);
                picked.push((layout, signature));
                if picked.len() >= cfg.options.max(1) {
                    break;
                }
            } else if best_failure
                .as_ref()
                .is_none_or(|(b, _)| layout.report.failures().count() < b.report.failures().count())
            {
                best_failure = Some((layout, search));
            }
        }
        if !picked.is_empty() {
            return Ok(picked.into_iter().map(|p| p.0).collect());
        }
    }
    let Some((mut layout, search)) = best_failure else {
        return Err(vec!["no arrangement gives every room a usable size; reduce or enlarge rooms".into()]);
    };
    layout.trace = search.replay(&problem, cfg.trace, &layout.building.plot);
    Ok(vec![layout])
}

fn rooms_total(program: &Program) -> f32 {
    program.rooms.iter().map(|r| r.area_m2).sum()
}

/// Roughly how much floor (m2) is left for rooms once the largest possible
/// house has its walls.
fn usable_space(program: &Program) -> f32 {
    let (w, d) = program.buildable();
    let inside = |v: i32| (v - 2 * EXTERIOR).max(0) as f32 / 1000.0;
    let (w, d) = (inside(w), inside(d));
    // Every inside wall is an edge of two rooms; treat rooms as squares.
    let edges: f32 = program.rooms.iter().map(|r| 4.0 * r.area_m2.sqrt()).sum();
    let walls = ((edges - 2.0 * (w + d)) / 2.0).max(0.0);
    w * d - walls * INTERIOR as f32 / 1000.0
}

fn over_budget(rooms: f32, space: f32) -> String {
    format!(
        "the rooms add up to {rooms:.1} m2, but after setbacks and walls the plot has space for about {space:.1} m2; \
         bring the total down to {:.1} m2 or less",
        space * 0.97
    )
}

/// If a program is hard to lay out because it is nearly too big for its plot,
/// says so and by how much.
pub fn space_hint(program: &Program) -> Option<String> {
    let (rooms, space) = (rooms_total(program), usable_space(program));
    (rooms > space * 0.97).then(|| over_budget(rooms, space))
}

/// Rooms that cannot fit even if they take the full width of the house.
fn too_wide(program: &Program) -> Vec<String> {
    let (w, d) = program.buildable();
    let inside = w.min(d) - 2 * EXTERIOR;
    let m = |mm: i32| mm as f32 / 1000.0;
    program
        .rooms
        .iter()
        .filter(|r| r.kind.rules().min_width > inside)
        .map(|r| {
            format!(
                "impossible: '{}' needs {:.1} m of usable width, but the house can only be {:.1} m wide inside",
                r.name, m(r.kind.rules().min_width), m(inside)
            )
        })
        .collect()
}

/// Which pairs of rooms sit next to each other.
fn adjacency(rects: &[Rect]) -> Vec<bool> {
    let n = rects.len();
    (0..n)
        .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
        .map(|(i, j)| shared(&rects[i], &rects[j]).0 >= DOOR_WALL)
        .collect()
}

/// One search from one random start. Running it again gives the same result.
#[derive(Clone, Copy)]
struct Search {
    seed: u64,
    restart: usize,
    iterations: usize,
}

impl Search {
    fn run(&self, p: &Problem, watch: impl FnMut(usize, &State)) -> (f32, State) {
        let rng = Rng(self.seed ^ (self.restart as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        anneal(p, rng, self.iterations, watch)
    }

    /// Searches once more and keeps `moments` of it, centred on the plot.
    fn replay(&self, p: &Problem, moments: usize, plot: &Rect) -> Vec<Vec<Rect>> {
        if moments == 0 {
            return vec![];
        }
        let every = (self.iterations / moments).max(1);
        let centred = |s: &State| -> Vec<Rect> {
            let (dx, dy) = ((plot.x0 + plot.x1 - s.w) / 2, (plot.y0 + plot.y1 - s.h) / 2);
            let moved = |r: Rect| Rect { x0: r.x0 + dx, y0: r.y0 + dy, x1: r.x1 + dx, y1: r.y1 + dy };
            p.rects(s).into_iter().map(moved).collect()
        };
        let mut out = vec![];
        let (_, best) = self.run(p, |step, state| {
            if step % every == 0 {
                out.push(centred(state));
            }
        });
        out.push(centred(&best));
        out
    }
}

fn run_parallel(p: &Problem, seed: u64, restarts: usize, iterations: usize) -> Vec<(Search, f32, State)> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(restarts.max(1));
    let mut all: Vec<(Search, f32, State)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let restart = next.fetch_add(1, Ordering::Relaxed);
                        if restart >= restarts {
                            return mine;
                        }
                        let search = Search { seed, restart, iterations };
                        let (cost, state) = search.run(p, |_, _| {});
                        mine.push((search, cost, state));
                    }
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    // Same seed, same answer, however the threads were scheduled.
    all.sort_by_key(|a| a.0.restart);
    all
}

// ---------------------------------------------------------------- the problem

pub(crate) struct Problem {
    pub n: usize,
    pub kinds: Vec<RoomKind>,
    rules: Vec<KindRules>,
    target: Vec<f32>,
    /// Sides of the house each room must touch.
    pub sides: Vec<Vec<Side>>,
    pub owner: Vec<Option<usize>>,
    pub links: Vec<(usize, usize, LinkKind)>,
    pub street: Side,
    max: (i32, i32),
}

#[derive(Clone, Copy, Debug)]
enum Node {
    Leaf(u8),
    /// `vertical`: the cut runs north-south, so `a` is west of `b`.
    /// Otherwise `a` is south of `b`.
    Split { vertical: bool, a: u8, b: u8 },
}

#[derive(Clone, Copy, Debug)]
struct State {
    /// `nodes[0]` is always the root; `2n - 1` are in use.
    nodes: [Node; 2 * MAX_ROOMS],
    /// How much each room is stretched or shrunk from its target area.
    factor: [f32; MAX_ROOMS],
    w: i32,
    h: i32,
}

/// Shared wall length between two rooms, and the gap between them.
pub(crate) fn shared(a: &Rect, b: &Rect) -> (i32, i32) {
    let ox = a.x1.min(b.x1) - a.x0.max(b.x0);
    let oy = a.y1.min(b.y1) - a.y0.max(b.y0);
    if ox >= 0 && oy >= 0 { (ox.max(oy), 0) } else { (0, (-ox).max(0) + (-oy).max(0)) }
}

/// Glass height for the main window of a room kind: (sill, height).
pub(crate) fn window_size(kind: RoomKind) -> (i32, i32) {
    match kind {
        RoomKind::Living | RoomKind::Dining => (300, 1800),
        RoomKind::Kitchen => (1050, 1050),
        RoomKind::Bedroom | RoomKind::Study => (900, 1200),
        _ => (1500, 600),
    }
}

impl Problem {
    fn new(p: &Program) -> Problem {
        let find = |s: &String| p.room_index(s).unwrap();
        let (w, h) = p.buildable();
        Problem {
            n: p.rooms.len(),
            kinds: p.rooms.iter().map(|r| r.kind).collect(),
            rules: p.rooms.iter().map(|r| r.kind.rules()).collect(),
            target: p.rooms.iter().map(|r| r.area_m2).collect(),
            sides: p
                .rooms
                .iter()
                .map(|r| match r.side {
                    Some(place) => place.sides().to_vec(),
                    None if r.kind == RoomKind::Garage => vec![p.street],
                    None => vec![],
                })
                .collect(),
            owner: p.rooms.iter().map(|r| r.private_to.as_ref().map(find)).collect(),
            links: p.links.iter().map(|l| (find(&l.a), find(&l.b), l.kind)).collect(),
            street: p.street,
            max: (w - EXTERIOR, h - EXTERIOR),
        }
    }

    fn rects(&self, s: &State) -> Vec<Rect> {
        let mut out = vec![Rect { x0: 0, y0: 0, x1: 0, y1: 0 }; self.n];
        let mut weight = [0f32; 2 * MAX_ROOMS];
        self.weigh(s, 0, &mut weight);
        place(s, 0, Rect { x0: 0, y0: 0, x1: s.w, y1: s.h }, &weight, &mut out);
        out
    }

    fn weigh(&self, s: &State, i: usize, out: &mut [f32]) -> f32 {
        out[i] = match s.nodes[i] {
            // Add roughly the wall thickness a room of this size needs.
            Node::Leaf(r) => (self.target[r as usize].sqrt() + 0.18).powi(2) * s.factor[r as usize],
            Node::Split { a, b, .. } => self.weigh(s, a as usize, out) + self.weigh(s, b as usize, out),
        };
        out[i]
    }

    /// Outside wall length of a room on one side of the house, or how far the
    /// room is from that side.
    pub fn outside(&self, r: &Rect, all: &Rect, side: Side) -> (i32, i32) {
        let (len, gap) = match side {
            Side::North => (r.x1 - r.x0, all.y1 - r.y1),
            Side::South => (r.x1 - r.x0, r.y0 - all.y0),
            Side::East => (r.y1 - r.y0, all.x1 - r.x1),
            Side::West => (r.y1 - r.y0, r.x0 - all.x0),
        };
        (if gap == 0 { len } else { 0 }, gap)
    }

    /// The room the front door should open into, preferring a hall.
    pub fn entry(&self, rects: &[Rect], all: &Rect) -> Option<usize> {
        (0..self.n)
            .filter(|&i| self.rules[i].pass_through.is_some())
            .filter(|&i| self.outside(&rects[i], all, self.street).0 >= 1500)
            .min_by_key(|&i| self.rules[i].pass_through)
    }

    /// How bad a layout is. Broken requirements cost whole points and grow
    /// with distance from being met, which gives the search a slope to follow.
    fn cost(&self, s: &State, rects: &mut [Rect]) -> f32 {
        let all = Rect { x0: 0, y0: 0, x1: s.w, y1: s.h };
        let mut weight = [0f32; 2 * MAX_ROOMS];
        self.weigh(s, 0, &mut weight);
        place(s, 0, all, &weight, rects);

        let n = self.n;
        let m = |mm: i32| mm as f32 / 1000.0;
        let mut cost = 0.0;
        let entry = self.entry(rects, &all);

        for i in 0..n {
            let (r, rule, kind) = (&rects[i], &self.rules[i], self.kinds[i]);
            let half = |outer: bool| if outer { EXTERIOR / 2 } else { INTERIOR / 2 };
            let w = r.x1 - r.x0 - half(r.x0 == 0) - half(r.x1 == s.w);
            let h = r.y1 - r.y0 - half(r.y0 == 0) - half(r.y1 == s.h);
            let (short, long) = (w.min(h).max(1), w.max(h).max(1));

            let error = (m(w) * m(h) / self.target[i] - 1.0).abs();
            let slack = if kind == RoomKind::Hall { 0.40 } else { 0.10 };
            cost += error * if kind == RoomKind::Hall { 0.5 } else { 2.0 };
            cost += (error - slack).max(0.0) * 25.0;
            if short < rule.min_width {
                cost += 1.0 + m(rule.min_width - short) * 6.0;
            }
            let aspect = long as f32 / short as f32;
            if aspect > rule.max_aspect {
                cost += 1.0 + (aspect - rule.max_aspect) * 3.0;
            }
            if kind != RoomKind::Hall {
                cost += (aspect - 1.4).max(0.0) * 0.3;
            }

            for &side in &self.sides[i] {
                let need = if kind == RoomKind::Garage { 2900 } else { 1200 };
                let (len, gap) = self.outside(r, &all, side);
                if len < need {
                    cost += 3.0 + m(gap) + m(need - len.max(0)) * 0.5;
                }
            }
            if rule.daylight {
                let glass = self.target[i] * 0.125 / m(window_size(kind).1);
                let need = glass + 0.4 + if entry == Some(i) { 1.4 } else { 0.0 };
                let have: f32 =
                    Side::ALL.iter().map(|&d| (m(self.outside(r, &all, d).0) - 0.6).max(0.0)).sum();
                if have < need {
                    let gap = Side::ALL.iter().map(|&d| self.outside(r, &all, d).1).min().unwrap();
                    cost += 2.0 + (need - have) + m(gap);
                }
            }
        }

        let missing = |i: usize, j: usize, need: i32| {
            let (len, gap) = shared(&rects[i], &rects[j]);
            if len >= need { 0.0 } else { 1.0 + m(need - len) * 0.6 + m(gap) }
        };
        for &(a, b, kind) in &self.links {
            if kind == LinkKind::Apart {
                let len = shared(&rects[a], &rects[b]).0;
                cost += if len > 0 { 2.5 + m(len) } else { 0.0 };
                continue;
            }
            cost += 2.5 * missing(a, b, if kind == LinkKind::Open { PASSAGE_WALL } else { DOOR_WALL });
        }
        for i in 0..n {
            if let Some(o) = self.owner[i] {
                cost += 3.0 * missing(i, o, DOOR_WALL);
            }
        }

        // Good practice rather than a requirement: food should not travel far.
        for k in (0..n).filter(|&i| self.kinds[i] == RoomKind::Kitchen) {
            for d in (0..n).filter(|&i| self.kinds[i] == RoomKind::Dining) {
                cost += 0.6 * missing(k, d, DOOR_WALL);
            }
        }

        // Can people walk from the front door to every room?
        match entry {
            None => {
                let nearest = (0..n)
                    .filter(|&i| self.rules[i].pass_through.is_some())
                    .map(|i| self.outside(&rects[i], &all, self.street).1)
                    .min();
                cost += 8.0 + m(nearest.unwrap_or(0));
            }
            Some(e) => {
                if self.kinds[e] != RoomKind::Hall && self.kinds.contains(&RoomKind::Hall) {
                    cost += 1.0;
                }
                let route = self.routes(rects, e);
                for i in 0..n {
                    if self.owner[i].is_some() || self.kinds[i] == RoomKind::Garage || i == e {
                        continue;
                    }
                    match route[i] {
                        // Reaching a bedroom through the kitchen works but is poor.
                        Some(via) if self.rules[i].pass_through.is_none() => {
                            cost += self.rules[via].pass_through.unwrap_or(0) as f32 * 0.5
                        }
                        Some(_) => {}
                        None => {
                            let near = (0..n)
                                .filter(|&j| j != i && self.rules[j].pass_through.is_some())
                                .map(|j| missing(i, j, DOOR_WALL))
                                .fold(f32::MAX, f32::min);
                            cost += 3.0 + if near == f32::MAX { 0.0 } else { near };
                        }
                    }
                }
            }
        }
        let long = s.w.max(s.h) as f32 / s.w.min(s.h) as f32;
        cost + (long - 1.6).max(0.0) * 2.0
    }

    /// For every room, the best room to enter it from, walking only through
    /// rooms people may pass through. `None` means it cannot be reached.
    pub fn routes(&self, rects: &[Rect], entry: usize) -> [Option<usize>; MAX_ROOMS] {
        let mut via = [None; MAX_ROOMS];
        let mut done = [false; MAX_ROOMS];
        via[entry] = Some(entry);
        // Always walk on from the best kind of room first (halls, then living).
        while let Some(i) = (0..self.n)
            .filter(|&i| via[i].is_some() && !done[i] && self.rules[i].pass_through.is_some())
            .min_by_key(|&i| self.rules[i].pass_through)
        {
            done[i] = true;
            for j in 0..self.n {
                if via[j].is_none() && self.owner[j].is_none() && shared(&rects[i], &rects[j]).0 >= DOOR_WALL {
                    via[j] = Some(i);
                }
            }
        }
        via
    }
}

fn place(s: &State, i: usize, r: Rect, weight: &[f32], out: &mut [Rect]) {
    match s.nodes[i] {
        Node::Leaf(room) => out[room as usize] = r,
        Node::Split { vertical, a, b } => {
            let (a, b) = (a as usize, b as usize);
            let share = weight[a] / (weight[a] + weight[b]);
            let cut = |lo: i32, hi: i32| lo + ((hi - lo) as f32 * share / GRID as f32).round() as i32 * GRID;
            let (mut ra, mut rb) = (r, r);
            if vertical {
                let x = cut(r.x0, r.x1);
                (ra.x1, rb.x0) = (x, x);
            } else {
                let y = cut(r.y0, r.y1);
                (ra.y1, rb.y0) = (y, y);
            }
            place(s, a, ra, weight, out);
            place(s, b, rb, weight, out);
        }
    }
}

// ----------------------------------------------------------------- the search

/// SplitMix64: tiny, fast, and the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

impl State {
    fn random(p: &Problem, rng: &mut Rng) -> State {
        let n = p.n;
        let mut nodes = [Node::Leaf(0); 2 * MAX_ROOMS];
        let mut free = 1;
        // Grow a random tree by repeatedly splitting a random leaf.
        for room in 1..n {
            let mut leaf = rng.below(free);
            while !matches!(nodes[leaf], Node::Leaf(_)) {
                leaf = rng.below(free);
            }
            nodes[free] = nodes[leaf];
            nodes[free + 1] = Node::Leaf(room as u8);
            nodes[leaf] = Node::Split { vertical: rng.below(2) == 0, a: free as u8, b: free as u8 + 1 };
            free += 2;
        }
        let gross: f32 = p.target.iter().map(|a| (a.sqrt() + 0.18).powi(2)).sum::<f32>() * 1e6;
        let w = (gross.sqrt() * (0.75 + 0.6 * rng.unit())).min(p.max.0 as f32);
        let mut s = State { nodes, factor: [1.0; MAX_ROOMS], w: w as i32, h: (gross / w) as i32 };
        s.clamp(p);
        s
    }

    fn clamp(&mut self, p: &Problem) {
        let f = |v: i32, max: i32| (v / GRID * GRID).clamp(2700 / GRID * GRID, max / GRID * GRID);
        self.w = f(self.w, p.max.0);
        self.h = f(self.h, p.max.1);
    }

    fn contains(&self, i: usize, target: usize) -> bool {
        i == target
            || matches!(self.nodes[i], Node::Split { a, b, .. }
                if self.contains(a as usize, target) || self.contains(b as usize, target))
    }

    fn mutate(&mut self, p: &Problem, rng: &mut Rng) {
        let count = 2 * p.n - 1;
        match rng.below(100) {
            // Swap two rooms, or two whole groups of rooms.
            0..45 => {
                let leaves_only = rng.below(3) > 0;
                let (i, j) = (1 + rng.below(count - 1), 1 + rng.below(count - 1));
                let leaf = |k: usize| matches!(self.nodes[k], Node::Leaf(_));
                if (!leaves_only || leaf(i) && leaf(j)) && !self.contains(i, j) && !self.contains(j, i) {
                    self.nodes.swap(i, j);
                }
            }
            // Turn a cut the other way, and/or mirror it.
            45..62 => {
                let i = rng.below(count);
                if let Node::Split { vertical, a, b } = &mut self.nodes[i] {
                    if rng.below(3) > 0 {
                        *vertical = !*vertical;
                    }
                    if rng.below(2) == 0 {
                        std::mem::swap(a, b);
                    }
                }
            }
            // Take a group out and put it back somewhere else.
            62..78 => self.reattach(count, rng),
            78..90 => {
                let i = rng.below(p.n);
                let (lo, hi) = if p.kinds[i] == RoomKind::Hall { (0.6, 1.7) } else { (0.88, 1.18) };
                self.factor[i] = (self.factor[i] + (rng.unit() - 0.5) * 0.25).clamp(lo, hi);
            }
            90..95 => {
                let k = 0.88 + 0.25 * rng.unit();
                self.w = (self.w as f32 * k) as i32;
                self.h = (self.h as f32 / k) as i32;
                self.clamp(p);
            }
            _ => {
                let d = (rng.below(13) as i32 - 6) * GRID;
                if rng.below(2) == 0 { self.w += d } else { self.h += d }
                self.clamp(p);
            }
        }
    }

    fn reattach(&mut self, count: usize, rng: &mut Rng) {
        let parent = rng.below(count);
        let Node::Split { vertical, a, b } = self.nodes[parent] else { return };
        let (moved, sibling) = if rng.below(2) == 0 { (a, b) } else { (b, a) };
        // The sibling takes the parent's place, which frees the sibling's slot.
        self.nodes[parent] = self.nodes[sibling as usize];
        let target = rng.below(count);
        if target == sibling as usize || self.contains(moved as usize, target) {
            self.nodes[parent] = Node::Split { vertical, a, b };
            return;
        }
        self.nodes[sibling as usize] = self.nodes[target];
        let (a, b) = if rng.below(2) == 0 { (sibling, moved) } else { (moved, sibling) };
        self.nodes[target] = Node::Split { vertical: rng.below(2) == 0, a, b };
    }
}

/// Simulated annealing: accept worse layouts often at first, rarely later.
/// `watch` sees the layout at the start of every step.
fn anneal(p: &Problem, mut rng: Rng, iterations: usize, mut watch: impl FnMut(usize, &State)) -> (f32, State) {
    const HOT: f32 = 5.0;
    const COLD: f32 = 0.03;
    let mut rects = vec![Rect { x0: 0, y0: 0, x1: 0, y1: 0 }; p.n];
    let mut now = State::random(p, &mut rng);
    let mut now_cost = p.cost(&now, &mut rects);
    let (mut best, mut best_cost) = (now, now_cost);
    for step in 0..iterations {
        watch(step, &now);
        let heat = HOT * (COLD / HOT).powf(step as f32 / iterations as f32);
        let mut next = now;
        next.mutate(p, &mut rng);
        let cost = p.cost(&next, &mut rects);
        if cost <= now_cost || rng.unit() < ((now_cost - cost) / heat).exp() {
            (now, now_cost) = (next, cost);
            if cost < best_cost {
                (best, best_cost) = (next, cost);
            }
        }
    }
    (best_cost, best)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves must never lose, duplicate or overlap a room.
    #[test]
    fn every_move_keeps_a_perfect_tiling() {
        let rooms = (0..9)
            .map(|i| RoomSpec {
                name: format!("r{i}"),
                kind: RoomKind::Living,
                area_m2: 9.0 + i as f32,
                side: None,
                private_to: None,
            })
            .collect();
        let program = Program {
            plot: PlotSpec { width_m: 20.0, depth_m: 20.0, setback_m: 1.0 },
            street: Side::South,
            rooms,
            links: vec![],
            assumptions: vec![],
            unsupported: vec![],
        };
        let p = Problem::new(&program);
        let mut rng = Rng(7);
        let mut s = State::random(&p, &mut rng);
        for _ in 0..20_000 {
            s.mutate(&p, &mut rng);
            let rects = p.rects(&s);
            let area: i64 = rects.iter().map(|r| (r.x1 - r.x0) as i64 * (r.y1 - r.y0) as i64).sum();
            assert_eq!(area, s.w as i64 * s.h as i64);
            for i in 0..9 {
                for j in 0..i {
                    let (a, b) = (&rects[i], &rects[j]);
                    assert!(a.x1 <= b.x0 || b.x1 <= a.x0 || a.y1 <= b.y0 || b.y1 <= a.y0);
                }
            }
        }
    }
}
