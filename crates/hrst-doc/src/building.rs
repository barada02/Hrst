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

/// An enclosed area found by walking the walls, counter-clockwise.
#[derive(Clone, Debug)]
pub struct Face {
    pub points: Vec<Point>,
    /// Index into `Storey::walls` for the edge starting at each point.
    pub walls: Vec<usize>,
}

/// Everything derived from the wall graph.
pub struct Topology {
    pub faces: Vec<Face>,
    /// Faces on the left and right of each wall (walking a to b).
    /// `None` is the outside.
    pub sides: Vec<[Option<usize>; 2]>,
    /// The face each room's anchor falls in.
    pub room_face: Vec<Option<usize>>,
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

    /// Walks the planar graph and finds every enclosed area.
    ///
    /// Each wall is two half-edges, one per direction. Arriving at a vertex we
    /// leave by the next half-edge clockwise from where we came, which keeps
    /// the same face on our left until the loop closes.
    pub fn topology(&self) -> Topology {
        let n = self.walls.len();
        let from = |h: usize| if h % 2 == 0 { self.walls[h / 2].a } else { self.walls[h / 2].b };
        let to = |h: usize| from(h ^ 1);
        let mut out: Vec<Vec<usize>> = vec![vec![]; self.vertices.len()];
        for h in 0..2 * n {
            out[from(h)].push(h);
        }
        for list in &mut out {
            list.sort_by(|&p, &q| {
                let ang = |h: usize| {
                    let (a, b) = (self.vertices[from(h)], self.vertices[to(h)]);
                    ((b.y - a.y) as f64).atan2((b.x - a.x) as f64)
                };
                ang(p).total_cmp(&ang(q))
            });
        }
        let next = |h: usize| {
            let list = &out[to(h)];
            let i = list.iter().position(|&o| o == h ^ 1).unwrap();
            list[(i + list.len() - 1) % list.len()]
        };

        let mut face_of = vec![None; 2 * n];
        let mut seen = vec![false; 2 * n];
        let mut faces = vec![];
        for start in 0..2 * n {
            if seen[start] {
                continue;
            }
            let mut loop_ = vec![];
            let mut h = start;
            while !seen[h] {
                seen[h] = true;
                loop_.push(h);
                h = next(h);
            }
            let points: Vec<Point> = loop_.iter().map(|&h| self.vertices[from(h)]).collect();
            // The outside of the building comes out clockwise (negative).
            if twice_area(&points) > 0 {
                for &h in &loop_ {
                    face_of[h] = Some(faces.len());
                }
                faces.push(Face { points, walls: loop_.iter().map(|h| h / 2).collect() });
            }
        }
        let sides = (0..n).map(|w| [face_of[2 * w], face_of[2 * w + 1]]).collect();
        let room_face =
            self.rooms.iter().map(|r| faces.iter().position(|f| f.contains(r.anchor))).collect();
        Topology { faces, sides, room_face }
    }
}

impl Face {
    pub fn contains(&self, p: Point) -> bool {
        let n = self.points.len();
        let mut inside = false;
        for i in 0..n {
            let (a, b) = (self.points[i], self.points[(i + 1) % n]);
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < x {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

/// Twice the signed area (mm2); positive when counter-clockwise.
pub fn twice_area(p: &[Point]) -> i64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a.x as i64 * b.y as i64 - b.x as i64 * a.y as i64
        })
        .sum()
}
