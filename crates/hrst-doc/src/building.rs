use crate::program::{RoomKind, Side};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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

impl Building {
    /// Whether the parts fit together at all. The rest of the code relies on
    /// this, so ask it about every building that was read from a file.
    pub fn sound(&self) -> Result<(), String> {
        let near = |v: i32| (-1_000_000..=1_000_000).contains(&v);
        let size = |v: i32| (0..=100_000).contains(&v);
        let p = &self.plot;
        if ![p.x0, p.y0, p.x1, p.y1].into_iter().all(near) || p.x0 >= p.x1 || p.y0 >= p.y1 || !size(self.setback) {
            return Err("the plot has no sensible size".into());
        }
        if self.storeys.is_empty() || self.storeys.len() > 10 {
            return Err("there must be 1 to 10 storeys".into());
        }
        for s in &self.storeys {
            let name = &s.name;
            if s.walls.len() < 3 || s.walls.len() > 200 || s.openings.len() > 200 || s.rooms.len() > 100 {
                return Err(format!("{name}: the number of walls, openings or rooms makes no sense"));
            }
            if s.height < 1 || !size(s.height) || !s.vertices.iter().all(|v| near(v.x) && near(v.y)) {
                return Err(format!("{name}: a height or a corner is out of range"));
            }
            for (i, w) in s.walls.iter().enumerate() {
                let (Some(a), Some(b)) = (s.vertices.get(w.a), s.vertices.get(w.b)) else {
                    return Err(format!("{name}: wall {} ends at a corner that does not exist", w.id));
                };
                if a == b || w.thickness < 1 || w.thickness > 5000 {
                    return Err(format!("{name}: wall {} has no length or a strange thickness", w.id));
                }
                if s.walls[..i].iter().any(|v| v.id == w.id) {
                    return Err(format!("{name}: two walls have the number {}", w.id));
                }
            }
            for o in &s.openings {
                if s.wall_index(o.wall).is_none() {
                    return Err(format!("{name}: opening {} is in a wall that does not exist", o.id));
                }
                if ![o.offset, o.width, o.sill, o.height].into_iter().all(size) || o.width == 0 || o.height == 0 {
                    return Err(format!("{name}: opening {} has a size that makes no sense", o.id));
                }
            }
            if !s.rooms.iter().all(|r| near(r.anchor.x) && near(r.anchor.y)) {
                return Err(format!("{name}: a room is out of range"));
            }
        }
        Ok(())
    }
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

    /// Usable floor area of a face in m2, excluding wall thickness.
    /// Exact when all corners are right angles.
    pub fn net_area(&self, f: &Face) -> f64 {
        let n = f.points.len();
        let mut area = twice_area(&f.points) as f64 / 2.0;
        for i in 0..n {
            let (p, q, r) = (f.points[i], f.points[(i + 1) % n], f.points[(i + 2) % n]);
            let t0 = self.walls[f.walls[i]].thickness as f64 / 2.0;
            let t1 = self.walls[f.walls[(i + 1) % n]].thickness as f64 / 2.0;
            area -= ((q.x - p.x) as f64).hypot((q.y - p.y) as f64) * t0;
            // The strips along two walls overlap at the corner between them.
            area += t0 * t1 * cross(p, q, r).signum() as f64;
        }
        area / 1e6
    }

    /// Usable east-west and north-south size of a face in mm.
    pub fn net_size(&self, f: &Face) -> (i32, i32) {
        let n = f.points.len();
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for i in 0..n {
            let (p, q) = (f.points[i], f.points[(i + 1) % n]);
            let t = self.walls[f.walls[i]].thickness / 2;
            // Counter-clockwise, so the inside is on the left of p -> q.
            if p.x == q.x {
                let x = if q.y > p.y { p.x - t } else { p.x + t };
                lo.0 = lo.0.min(x);
                hi.0 = hi.0.max(x);
            } else if p.y == q.y {
                let y = if q.x > p.x { p.y + t } else { p.y - t };
                lo.1 = lo.1.min(y);
                hi.1 = hi.1.max(y);
            }
        }
        (hi.0 - lo.0, hi.1 - lo.1)
    }

    /// The compass side a wall faces, if it is an outside wall.
    pub fn facing(&self, topo: &Topology, wall: usize) -> Option<Side> {
        let (a, b) = self.ends(&self.walls[wall]);
        let (mut dx, mut dy) = (b.x - a.x, b.y - a.y);
        match topo.sides[wall] {
            [Some(_), None] => {}
            [None, Some(_)] => (dx, dy) = (-dx, -dy),
            _ => return None,
        }
        // Inside is now on the left, so outside is the right-hand normal.
        let (nx, ny) = (dy, -dx);
        Some(match (nx.abs() > ny.abs(), nx > 0, ny > 0) {
            (true, true, _) => Side::East,
            (true, false, _) => Side::West,
            (false, _, true) => Side::North,
            (false, _, false) => Side::South,
        })
    }

    /// Outer bounds including wall thickness.
    pub fn bounds(&self) -> Rect {
        let mut r = Rect { x0: i32::MAX, y0: i32::MAX, x1: i32::MIN, y1: i32::MIN };
        for w in &self.walls {
            let (a, b) = self.ends(w);
            let t = w.thickness / 2;
            for p in [a, b] {
                r.x0 = r.x0.min(p.x - t);
                r.y0 = r.y0.min(p.y - t);
                r.x1 = r.x1.max(p.x + t);
                r.y1 = r.y1.max(p.y + t);
            }
        }
        r
    }

    /// Builds the wall graph for a set of rectangles that tile an area.
    /// Shared sides become one wall, split wherever a third wall meets them.
    pub fn from_rects(
        rooms: &[(String, RoomKind, Rect)],
        exterior: i32,
        interior: i32,
        height: i32,
    ) -> Storey {
        let mut corners: Vec<Point> = rooms
            .iter()
            .flat_map(|(_, _, r)| {
                [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| Point { x, y })
            })
            .collect();
        corners.sort();
        corners.dedup();

        // How many rooms touch each segment: one means it is an outside wall.
        let mut segments: HashMap<(usize, usize), u32> = HashMap::new();
        let mut order = vec![];
        for (_, _, r) in rooms {
            for (horizontal, at, lo, hi) in
                [(true, r.y0, r.x0, r.x1), (true, r.y1, r.x0, r.x1), (false, r.x0, r.y0, r.y1), (false, r.x1, r.y0, r.y1)]
            {
                let mut on: Vec<(i32, usize)> = corners
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| {
                        let (along, across) = if horizontal { (p.x, p.y) } else { (p.y, p.x) };
                        (across == at && along >= lo && along <= hi).then_some((along, i))
                    })
                    .collect();
                on.sort();
                for pair in on.windows(2) {
                    let key = (pair[0].1, pair[1].1);
                    let count = segments.entry(key).or_insert_with(|| {
                        order.push(key);
                        0
                    });
                    *count += 1;
                }
            }
        }
        let walls = order
            .iter()
            .enumerate()
            .map(|(i, key)| Wall {
                id: i as u32 + 1,
                a: key.0,
                b: key.1,
                thickness: if segments[key] == 1 { exterior } else { interior },
            })
            .collect();
        let rooms = rooms
            .iter()
            .enumerate()
            .map(|(i, (name, kind, r))| Room {
                id: i as u32 + 1,
                name: name.clone(),
                kind: *kind,
                anchor: Point { x: (r.x0 + r.x1) / 2, y: (r.y0 + r.y1) / 2 },
            })
            .collect();
        Storey { name: "Ground".into(), height, vertices: corners, walls, openings: vec![], rooms }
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

fn cross(a: Point, b: Point, c: Point) -> i64 {
    (b.x - a.x) as i64 * (c.y - b.y) as i64 - (b.y - a.y) as i64 * (c.x - b.x) as i64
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// Two rooms side by side below one wide room.
    fn sample() -> Storey {
        Storey::from_rects(
            &[
                ("A".into(), RoomKind::Living, rect(0, 0, 4000, 3000)),
                ("B".into(), RoomKind::Bedroom, rect(4000, 0, 7000, 3000)),
                ("C".into(), RoomKind::Hall, rect(0, 3000, 7000, 5000)),
            ],
            300,
            100,
            2700,
        )
    }

    #[test]
    fn finds_rooms_from_walls_alone() {
        let s = sample();
        let t = s.topology();
        assert_eq!(t.faces.len(), 3);
        assert_eq!(t.room_face.iter().flatten().count(), 3);
        // Euler: V - E + F = 1 for a connected plan, not counting the outside.
        assert_eq!(s.vertices.len() as i32 - s.walls.len() as i32 + 3, 1);
        // C's lower side is split where the A/B wall meets it.
        assert_eq!(t.faces[t.room_face[2].unwrap()].points.len(), 5);
    }

    #[test]
    fn net_area_excludes_walls() {
        let s = sample();
        let t = s.topology();
        let a = &t.faces[t.room_face[0].unwrap()];
        assert_eq!(s.net_size(a), (3800, 2800));
        assert!((s.net_area(a) - 3.8 * 2.8).abs() < 1e-9);
        let c = &t.faces[t.room_face[2].unwrap()];
        assert!((s.net_area(c) - 6.7 * 1.8).abs() < 1e-9);
    }

    #[test]
    fn outside_walls_know_their_side() {
        let s = sample();
        let t = s.topology();
        let mut count = HashMap::new();
        for w in 0..s.walls.len() {
            if let Some(side) = s.facing(&t, w) {
                *count.entry(side).or_insert(0) += 1;
            }
        }
        assert_eq!(count[&Side::South], 2);
        assert_eq!(count[&Side::North], 1);
        assert_eq!(count[&Side::West], 2);
        assert_eq!(count[&Side::East], 2);
    }

    #[test]
    fn broken_files_are_noticed() {
        let good = Building { plot: rect(-1000, -1000, 8000, 6000), setback: 500, street: Side::South, storeys: vec![sample()] };
        assert_eq!(good.sound(), Ok(()));
        let breaks: [fn(&mut Building); 6] = [
            |b| b.plot.x1 = -2000,
            |b| b.storeys.clear(),
            |b| b.storeys[0].walls[2].b = 99,
            |b| b.storeys[0].walls[2].a = b.storeys[0].walls[2].b,
            |b| b.storeys[0].vertices[0].x = i32::MIN,
            |b| {
                let kind = OpeningKind::Door;
                b.storeys[0].openings.push(Opening { id: 1, wall: 77, kind, offset: 1, width: 1, sill: 0, height: 1 });
            },
        ];
        for (i, spoil) in breaks.iter().enumerate() {
            let mut b = good.clone();
            spoil(&mut b);
            assert!(b.sound().is_err(), "case {i}");
        }
    }

    #[test]
    fn moving_a_wall_reshapes_rooms() {
        let mut s = sample();
        for p in &mut s.vertices {
            if p.x == 4000 {
                p.x = 4500;
            }
        }
        let t = s.topology();
        assert_eq!(s.net_size(&t.faces[t.room_face[0].unwrap()]).0, 4300);
        assert_eq!(s.net_size(&t.faces[t.room_face[1].unwrap()]).0, 2300);
    }
}
