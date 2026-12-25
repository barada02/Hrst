//! Judges a finished building against its program.
//!
//! Works only from walls and openings, never from the solver's own data.

use hrst_doc::*;
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct Check {
    pub rule: &'static str,
    pub ok: bool,
    pub detail: String,
    /// The rooms it is about. Empty if it is about the whole house.
    pub rooms: Vec<usize>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.failures().next().is_none()
    }
    pub fn failures(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| !c.ok)
    }
    fn add(&mut self, rule: &'static str, ok: bool, detail: String) {
        self.add_for(&[], rule, ok, detail);
    }
    fn add_for(&mut self, rooms: &[usize], rule: &'static str, ok: bool, detail: String) {
        self.checks.push(Check { rule, ok, detail, rooms: rooms.to_vec() });
    }
}

/// Facts about a storey that rules are written against.
pub struct Facts<'a> {
    pub storey: &'a Storey,
    pub topo: Topology,
}

impl<'a> Facts<'a> {
    pub fn new(storey: &'a Storey) -> Self {
        Facts { storey, topo: storey.topology() }
    }
    /// The enclosed area a room fills, if it is enclosed at all.
    pub fn face(&self, room: usize) -> Option<&Face> {
        self.topo.room_face[room].map(|f| &self.topo.faces[f])
    }
    pub fn area(&self, room: usize) -> f64 {
        self.face(room).map_or(0.0, |f| self.storey.net_area(f))
    }
    fn rooms_beside(&self, wall: usize) -> [Option<usize>; 2] {
        self.topo.sides[wall]
            .map(|f| f.and_then(|f| self.topo.room_face.iter().position(|r| *r == Some(f))))
    }
    /// Openings in the walls around a room, with the index of the wall.
    pub fn openings_of(&self, room: usize) -> impl Iterator<Item = (&Opening, usize)> {
        self.storey.openings.iter().filter_map(move |o| {
            let w = self.storey.wall_index(o.wall)?;
            self.rooms_beside(w).contains(&Some(room)).then_some((o, w))
        })
    }
    /// Walkable openings between two rooms.
    pub fn ways(&self, a: usize, b: usize) -> impl Iterator<Item = &Opening> {
        self.openings_of(a)
            .filter(move |(o, w)| a != b && o.kind.walkable() && self.rooms_beside(*w).contains(&Some(b)))
            .map(|(o, _)| o)
    }
    /// Length of wall two rooms share, in mm.
    pub fn shared_wall(&self, a: usize, b: usize) -> f64 {
        (0..self.storey.walls.len())
            .filter(|&w| {
                let s = self.rooms_beside(w);
                a != b && s.contains(&Some(a)) && s.contains(&Some(b))
            })
            .map(|w| self.storey.wall_len(&self.storey.walls[w]))
            .sum()
    }
    pub fn faces_side(&self, room: usize, side: Side) -> bool {
        (0..self.storey.walls.len()).any(|w| {
            self.rooms_beside(w).contains(&Some(room)) && self.storey.facing(&self.topo, w) == Some(side)
        })
    }
}

pub fn check(program: &Program, building: &Building) -> Report {
    let mut r = Report::default();
    let Some(storey) = building.storeys.first() else {
        r.add("structure", false, "the building has no storeys".into());
        return r;
    };
    let facts = Facts::new(storey);
    let name = |i: usize| &program.rooms[i].name;

    // The plan is sound: no crossing walls, one separate space per room.
    let crossing = crossing_walls(storey);
    r.add("no overlaps", crossing.is_none(), match crossing {
        Some((a, b)) => format!("walls {a} and {b} cross"),
        None => "no walls cross".into(),
    });
    let rooms_match = storey.rooms.len() == program.rooms.len()
        && storey.rooms.iter().zip(&program.rooms).all(|(a, b)| a.name == b.name && a.kind == b.kind);
    let mut faces: Vec<_> = facts.topo.room_face.iter().flatten().collect();
    faces.sort();
    faces.dedup();
    let separate = faces.len() == storey.rooms.len() && facts.topo.faces.len() == storey.rooms.len();
    r.add(
        "every room enclosed",
        rooms_match && separate,
        format!("{} rooms asked for, {} enclosed spaces", program.rooms.len(), facts.topo.faces.len()),
    );
    if !rooms_match {
        return r;
    }

    // It fits the plot.
    let (b, p, s) = (storey.bounds(), building.plot, building.setback);
    let fits = b.x0 >= p.x0 + s && b.y0 >= p.y0 + s && b.x1 <= p.x1 - s && b.y1 <= p.y1 - s;
    r.add(
        "fits plot",
        fits,
        format!("house is {:.1} x {:.1} m", (b.x1 - b.x0) as f64 / 1e3, (b.y1 - b.y0) as f64 / 1e3),
    );

    for (i, spec) in program.rooms.iter().enumerate() {
        let rules = spec.kind.rules();
        let area = facts.area(i);
        // Halls are whatever is needed to connect the rooms, so allow more.
        let (lo, hi) = if spec.kind == RoomKind::Hall { (0.5, 1.6) } else { (0.85, 1.15) };
        let ratio = area / spec.area_m2 as f64;
        r.add_for(
            &[i],
            "room area",
            ratio >= lo && ratio <= hi,
            format!("{}: {area:.1} m2, asked for {:.1}", name(i), spec.area_m2),
        );
        let (w, h) = facts.face(i).map_or((0, 0), |f| storey.net_size(f));
        r.add_for(
            &[i],
            "usable shape",
            w.min(h) >= rules.min_width && w.max(h) as f32 <= rules.max_aspect * w.min(h) as f32,
            format!(
                "{}: {:.2} x {:.2} m, a {} must be at least {:.1} m wide and at most {} times as long as wide",
                name(i), w as f64 / 1e3, h as f64 / 1e3, spec.kind, rules.min_width as f64 / 1e3, rules.max_aspect
            ),
        );
        if rules.daylight {
            let glass: f64 = facts
                .openings_of(i)
                .filter(|(o, w)| o.kind == OpeningKind::Window && storey.facing(&facts.topo, *w).is_some())
                .map(|(o, _)| o.width as f64 * o.height as f64 / 1e6)
                .sum();
            r.add_for(
                &[i],
                "daylight",
                glass >= area * 0.10,
                format!("{}: windows are {:.0}% of floor area, need 10%", name(i), glass / area.max(0.01) * 100.0),
            );
        }
        for &side in spec.side.map_or(&[][..], Place::sides) {
            r.add_for(
                &[i],
                "orientation",
                facts.faces_side(i, side),
                format!("{} on the {} side", name(i), format!("{side:?}").to_lowercase()),
            );
        }
        if spec.kind == RoomKind::Garage {
            let ok = facts.openings_of(i).any(|(o, _)| o.kind == OpeningKind::GarageDoor);
            r.add_for(&[i], "garage door", ok, format!("{} opens to the outside", name(i)));
        }
        if let Some(owner) = spec.private_to.as_ref().and_then(|o| program.room_index(o)) {
            let others = (0..program.rooms.len()).any(|j| j != owner && facts.ways(i, j).next().is_some());
            r.add_for(
                &[i, owner],
                "private room",
                facts.ways(i, owner).next().is_some() && !others,
                format!("{} opens only into {}", name(i), name(owner)),
            );
        }
    }

    for l in &program.links {
        let (Some(a), Some(b)) = (program.room_index(&l.a), program.room_index(&l.b)) else { continue };
        let (ok, what) = match l.kind {
            LinkKind::Door => (facts.ways(a, b).next().is_some(), "door between"),
            LinkKind::Open => {
                (facts.ways(a, b).any(|o| o.kind == OpeningKind::Passage && o.width >= 1200), "wide opening between")
            }
            LinkKind::Near => (facts.shared_wall(a, b) >= 1000.0, "shared wall between"),
            LinkKind::Apart => (facts.shared_wall(a, b) == 0.0, "no shared wall between"),
        };
        r.add_for(&[a, b], "connection", ok, format!("{what} {} and {}", l.a, l.b));
    }

    // Openings fit in their walls and leave space between each other.
    let mut bad = vec![];
    for (i, o) in storey.openings.iter().enumerate() {
        let len = storey.wall_index(o.wall).map_or(0.0, |w| storey.wall_len(&storey.walls[w]));
        let inside = o.offset >= 150 && (o.offset + o.width) as f64 <= len - 150.0 && o.sill + o.height < storey.height;
        let clear = storey.openings[..i]
            .iter()
            .all(|p| p.wall != o.wall || p.offset + p.width <= o.offset || o.offset + o.width <= p.offset);
        let wide = !o.kind.walkable() || o.width >= 750;
        if !(inside && clear && wide) {
            bad.push(o.id.to_string());
        }
    }
    r.add("openings fit", bad.is_empty(), match bad.is_empty() {
        true => format!("{} openings", storey.openings.len()),
        false => format!("bad openings: {}", bad.join(", ")),
    });

    // Walk in through the front door and see where you can get to.
    let n = program.rooms.len();
    let mut reached = vec![false; n];
    for i in 0..n {
        reached[i] = facts.openings_of(i).any(|(o, w)| {
            o.kind == OpeningKind::FrontDoor && storey.facing(&facts.topo, w) == Some(building.street)
        });
    }
    r.add("front door", reached.contains(&true), "front door faces the street".into());
    let mut queue: Vec<usize> = (0..n).filter(|&i| reached[i]).collect();
    while let Some(i) = queue.pop() {
        let through = program.rooms[i].kind.rules().pass_through.is_some();
        for j in 0..n {
            let owned = program.rooms[j].private_to.as_deref() == Some(name(i));
            if !reached[j] && (through || owned) && facts.ways(i, j).next().is_some() {
                reached[j] = true;
                queue.push(j);
            }
        }
    }
    for i in 0..n {
        // A garage may be entered from outside only.
        if program.rooms[i].kind != RoomKind::Garage {
            r.add_for(&[i], "reachable", reached[i], format!("{} without crossing a private room", name(i)));
        }
    }
    r
}

/// First pair of walls that meet anywhere other than a shared end.
fn crossing_walls(s: &Storey) -> Option<(u32, u32)> {
    let side = |a: Point, b: Point, c: Point| {
        ((b.x - a.x) as i64 * (c.y - a.y) as i64 - (b.y - a.y) as i64 * (c.x - a.x) as i64).signum()
    };
    let on = |a: Point, b: Point, c: Point| {
        side(a, b, c) == 0
            && c != a
            && c != b
            && c.x >= a.x.min(b.x)
            && c.x <= a.x.max(b.x)
            && c.y >= a.y.min(b.y)
            && c.y <= a.y.max(b.y)
    };
    for (i, w) in s.walls.iter().enumerate() {
        for v in &s.walls[..i] {
            let ((a, b), (c, d)) = (s.ends(w), s.ends(v));
            let proper = side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0;
            let same = (a, b) == (c, d) || (a, b) == (d, c);
            if proper || same || on(a, b, c) || on(a, b, d) || on(c, d, a) || on(c, d, b) {
                return Some((v.id, w.id));
            }
        }
    }
    None
}
