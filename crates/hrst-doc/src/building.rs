use crate::program::{RoomKind, Side};
use serde::{Deserialize, Serialize};

/// A point in plan, in whole millimetres, so geometry is exact.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// An axis-aligned rectangle in plan (mm).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// A straight wall between two vertices, measured on its centreline.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Wall {
    pub id: u32,
    pub a: usize,
    pub b: usize,
    pub thickness: i32,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    FrontDoor,
    GarageDoor,
    /// A wide opening with no door in it.
    Passage,
    Window,
}

impl OpeningKind {
    pub fn walkable(self) -> bool {
        self != OpeningKind::Window
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Opening {
    pub id: u32,
    pub wall: u32,
    pub kind: OpeningKind,
    /// Distance from the wall's `a` end to the near side of the opening.
    pub offset: i32,
    pub width: i32,
    pub sill: i32,
    pub height: i32,
}

/// A named room. Its shape is whatever walls enclose `anchor`, so moving a
/// wall reshapes the room without touching the room itself.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Room {
    pub id: u32,
    pub name: String,
    pub kind: RoomKind,
    pub anchor: Point,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Storey {
    pub name: String,
    pub height: i32,
    pub vertices: Vec<Point>,
    pub walls: Vec<Wall>,
    pub openings: Vec<Opening>,
    pub rooms: Vec<Room>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Building {
    pub plot: Rect,
    pub setback: i32,
    pub street: Side,
    pub storeys: Vec<Storey>,
}

impl Storey {
    pub fn wall_index(&self, id: u32) -> Option<usize> {
        self.walls.iter().position(|w| w.id == id)
    }

    pub fn ends(&self, w: &Wall) -> (Point, Point) {
        (self.vertices[w.a], self.vertices[w.b])
    }

    pub fn wall_len(&self, w: &Wall) -> f64 {
        let (a, b) = self.ends(w);
        ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
    }
}
