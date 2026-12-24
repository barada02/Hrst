use serde::{Deserialize, Serialize};
use std::fmt;

/// Compass side. North is +y, east is +x.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    North,
    East,
    South,
    West,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::North, Side::East, Side::South, Side::West];
}

/// Where in the house a room should be: along one side, or in a corner.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    North,
    East,
    South,
    West,
    NorthEast,
    SouthEast,
    SouthWest,
    NorthWest,
}

impl Place {
    /// The outside walls the room must have.
    pub fn sides(self) -> &'static [Side] {
        use Side::*;
        match self {
            Place::North => &[North],
            Place::East => &[East],
            Place::South => &[South],
            Place::West => &[West],
            Place::NorthEast => &[North, East],
            Place::SouthEast => &[South, East],
            Place::SouthWest => &[South, West],
            Place::NorthWest => &[North, West],
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    Living,
    Kitchen,
    Dining,
    Bedroom,
    Bathroom,
    Wc,
    Hall,
    Study,
    Utility,
    Storage,
    Garage,
    Prayer,
}

/// Design rules for one kind of room. These are common-sense planning
/// defaults, not building-code values.
pub struct KindRules {
    /// Smallest usable (wall to wall) width in mm.
    pub min_width: i32,
    /// Longest allowed length / width ratio.
    pub max_aspect: f32,
    /// Must have window area of at least 10% of its floor area.
    pub daylight: bool,
    /// People may walk through this room to reach another one.
    /// Lower is a better route; `None` means never.
    pub pass_through: Option<u8>,
}

impl RoomKind {
    pub fn rules(self) -> KindRules {
        use RoomKind::*;
        let (min_width, max_aspect, daylight, pass_through) = match self {
            Living => (3000, 2.0, true, Some(1)),
            Dining => (2300, 2.2, true, Some(2)),
            Kitchen => (1800, 2.6, true, Some(3)),
            Hall => (1000, 12.0, false, Some(0)),
            Bedroom => (2500, 1.9, true, None),
            Study => (2000, 2.0, true, None),
            Bathroom => (1500, 2.4, false, None),
            Wc => (900, 2.6, false, None),
            Utility => (1400, 2.8, false, None),
            Storage => (900, 3.2, false, None),
            Garage => (2800, 2.6, false, None),
            Prayer => (1200, 2.2, false, None),
        };
        KindRules { min_width, max_aspect, daylight, pass_through }
    }
}

impl fmt::Display for RoomKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", format!("{self:?}").to_lowercase())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlotSpec {
    /// East-west size in metres.
    pub width_m: f32,
    /// North-south size in metres.
    pub depth_m: f32,
    /// Clear strip kept free on every side, in metres.
    #[serde(default = "default_setback")]
    pub setback_m: f32,
}

fn default_setback() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoomSpec {
    pub name: String,
    pub kind: RoomKind,
    /// Usable floor area in square metres.
    pub area_m2: f32,
    /// The room must have an outside wall here; a corner means both sides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Place>,
    /// For an ensuite or walk-in closet: the only room it opens into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_to: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// Joined by a door.
    Door,
    /// Joined by a wide opening without a door.
    Open,
    /// Side by side, sharing a wall.
    Near,
    /// Must not share a wall.
    Apart,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LinkSpec {
    pub a: String,
    pub b: String,
    pub kind: LinkKind,
}

/// A complete statement of intent for a one-storey house.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub plot: PlotSpec,
    /// Side of the plot where the street is. The front door faces it.
    #[serde(default = "default_street")]
    pub street: Side,
    pub rooms: Vec<RoomSpec>,
    #[serde(default)]
    pub links: Vec<LinkSpec>,
    /// Anything the author had to decide that the brief did not say.
    #[serde(default)]
    pub assumptions: Vec<String>,
    /// Requests in the brief that this program cannot express. The client
    /// must be told about these: no later check can notice them.
    #[serde(default)]
    pub unsupported: Vec<String>,
}

fn default_street() -> Side {
    Side::South
}

pub const MAX_ROOMS: usize = 16;

impl Program {
    pub fn room_index(&self, name: &str) -> Option<usize> {
        self.rooms.iter().position(|r| r.name == name)
    }

    /// Footprint limits (outer wall face to outer wall face) in mm.
    pub fn buildable(&self) -> (i32, i32) {
        let f = |v: f32| ((v - 2.0 * self.plot.setback_m) * 1000.0).round() as i32;
        (f(self.plot.width_m), f(self.plot.depth_m))
    }

    /// Problems that make this program meaningless or impossible, worded so
    /// that whoever wrote it (person or AI) can fix it.
    pub fn validate(&self) -> Vec<String> {
        let mut e = vec![];
        let sane = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
        let p = &self.plot;
        if !sane(p.width_m, 3.0, 200.0) || !sane(p.depth_m, 3.0, 200.0) {
            e.push("plot width_m and depth_m must be between 3 and 200".into());
        }
        if !sane(p.setback_m, 0.0, 50.0) {
            e.push("plot setback_m must be between 0 and 50".into());
        }
        if self.rooms.len() < 2 || self.rooms.len() > MAX_ROOMS {
            e.push(format!("there must be 2 to {MAX_ROOMS} rooms, found {}", self.rooms.len()));
        }
        for (i, r) in self.rooms.iter().enumerate() {
            if r.name.trim().is_empty() {
                e.push(format!("room number {} has no name", i + 1));
            }
            if self.rooms[..i].iter().any(|o| o.name == r.name) {
                e.push(format!("room name '{}' is used twice", r.name));
            }
            let min_w = r.kind.rules().min_width as f32 / 1000.0;
            if !sane(r.area_m2, min_w * min_w, 400.0) {
                e.push(format!(
                    "'{}': area_m2 {} is out of range for a {} (at least {:.1})",
                    r.name, r.area_m2, r.kind, min_w * min_w
                ));
            }
            if let Some(owner) = &r.private_to {
                match self.room_index(owner) {
                    None => e.push(format!("'{}': private_to names unknown room '{owner}'", r.name)),
                    Some(o) if o == i => e.push(format!("'{}' cannot be private to itself", r.name)),
                    Some(o) if self.rooms[o].private_to.is_some() => {
                        e.push(format!("'{}': private_to cannot point at another private room", r.name))
                    }
                    _ => {}
                }
                if r.kind.rules().pass_through.is_some() {
                    e.push(format!("'{}': a {} cannot be private_to another room", r.name, r.kind));
                }
            }
        }
        for (i, l) in self.links.iter().enumerate() {
            let clash = |o: &&LinkSpec| {
                ((&o.a, &o.b) == (&l.a, &l.b) || (&o.a, &o.b) == (&l.b, &l.a))
                    && (o.kind == LinkKind::Apart) != (l.kind == LinkKind::Apart)
            };
            if self.links[..i].iter().any(|o| clash(&o)) {
                e.push(format!("'{}' and '{}' are asked to be both together and apart", l.a, l.b));
            }
            for n in [&l.a, &l.b] {
                if self.room_index(n).is_none() {
                    e.push(format!("link names unknown room '{n}'"));
                }
            }
            if l.a == l.b {
                e.push(format!("link joins '{}' to itself", l.a));
            }
        }
        if !self.rooms.iter().any(|r| r.kind.rules().pass_through.is_some()) {
            e.push("at least one hall, living, dining or kitchen room is needed to enter the house".into());
        }
        if e.is_empty() {
            let (w, d) = self.buildable();
            if w < 3000 || d < 3000 {
                e.push(format!(
                    "after setbacks only {:.1} x {:.1} m can be built on, which is too small",
                    w as f32 / 1000.0, d as f32 / 1000.0
                ));
            } else {
                let rooms: f32 = self.rooms.iter().map(|r| r.area_m2).sum();
                let build = w as f32 * d as f32 / 1e6;
                // Walls take roughly a tenth of the footprint at best.
                if rooms * 1.08 > build {
                    e.push(format!(
                        "impossible: rooms add up to {rooms:.1} m2 plus walls, but only {build:.1} m2 can be built on"
                    ));
                }
            }
        }
        e
    }
}
