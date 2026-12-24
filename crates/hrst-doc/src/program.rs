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
    /// The room must have an outside wall on this side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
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
}
