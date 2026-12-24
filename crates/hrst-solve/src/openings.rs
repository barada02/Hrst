//! Adds doors, passages and windows to a room arrangement.

use crate::search::{Problem, shared, window_size};
use crate::{EXTERIOR, INTERIOR, STOREY_HEIGHT};
use hrst_doc::*;

/// Gap kept between two openings in one wall (mm).
const BETWEEN: i32 = 200;

struct Builder {
    storey: Storey,
    topo: Topology,
    /// Room index on each side of each wall.
    beside: Vec<[Option<usize>; 2]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Position {
    Corner,
    Middle,
}

impl Builder {
    /// Clear lengths of a wall where an opening may still go.
    fn gaps(&self, wall: usize) -> Vec<(i32, i32)> {
        let w = &self.storey.walls[wall];
        // Stay clear of whatever wall joins at the ends.
        let end = if w.thickness == EXTERIOR { 250 } else { 160 };
        let mut used: Vec<(i32, i32)> = self
            .storey
            .openings
            .iter()
            .filter(|o| o.wall == w.id)
            .map(|o| (o.offset - BETWEEN, o.offset + o.width + BETWEEN))
            .collect();
        used.sort();
        let mut at = end;
        let mut out = vec![];
        for (lo, hi) in used {
            out.push((at, lo));
            at = at.max(hi);
        }
        out.push((at, self.storey.wall_len(w) as i32 - end));
        out.retain(|(lo, hi)| hi > lo);
        out
    }

    fn widest_gap(&self, wall: usize) -> i32 {
        self.gaps(wall).iter().map(|(a, b)| b - a).max().unwrap_or(0)
    }

    fn add(&mut self, wall: usize, kind: OpeningKind, width: i32, (sill, height): (i32, i32), pos: Position) -> bool {
        let Some((lo, hi)) = self.gaps(wall).into_iter().max_by_key(|(a, b)| b - a) else { return false };
        if hi - lo < width {
            return false;
        }
        let offset = match pos {
            Position::Corner => lo,
            Position::Middle => lo + (hi - lo - width) / 2,
        };
        self.storey.openings.push(Opening {
            id: self.storey.openings.len() as u32 + 1,
            wall: self.storey.walls[wall].id,
            kind,
            offset,
            width,
            sill,
            height,
        });
        true
    }

    fn wall_between(&self, a: usize, b: usize) -> Option<usize> {
        self.beside.iter().position(|s| *s == [Some(a), Some(b)] || *s == [Some(b), Some(a)])
    }

    fn joined(&self, a: usize, b: usize) -> bool {
        self.wall_between(a, b).is_some_and(|w| {
            let id = self.storey.walls[w].id;
            self.storey.openings.iter().any(|o| o.wall == id && o.kind.walkable())
        })
    }

    fn door(&mut self, a: usize, b: usize) {
        if self.joined(a, b) {
            return;
        }
        let Some(wall) = self.wall_between(a, b) else { return };
        use RoomKind::*;
        let small = [a, b].iter().any(|&r| matches!(self.storey.rooms[r].kind, Bathroom | Wc | Storage | Utility));
        let width = self.widest_gap(wall).min(if small { 800 } else { 900 });
        if width >= 750 {
            self.add(wall, OpeningKind::Door, width, (0, 2100), Position::Corner);
        }
    }

    fn outside_walls(&self, room: usize, side: Option<Side>) -> Vec<usize> {
        (0..self.beside.len())
            .filter(|&w| self.beside[w].contains(&Some(room)) && self.beside[w].contains(&None))
            .filter(|&w| side.is_none() || self.storey.facing(&self.topo, w) == side)
            .collect()
    }
}

pub(crate) fn build(program: &Program, p: &Problem, rects: &[Rect]) -> Building {
    let mm = |m: f32| (m * 1000.0).round() as i32;
    let plot = Rect { x0: 0, y0: 0, x1: mm(program.plot.width_m), y1: mm(program.plot.depth_m) };
    let all = Rect {
        x0: 0,
        y0: 0,
        x1: rects.iter().map(|r| r.x1).max().unwrap_or(0),
        y1: rects.iter().map(|r| r.y1).max().unwrap_or(0),
    };
    let entry = p.entry(rects, &all);

    // Centre the house on its plot.
    let (dx, dy) = ((plot.x1 - all.x1) / 2, (plot.y1 - all.y1) / 2);
    let tiles: Vec<_> = program
        .rooms
        .iter()
        .zip(rects)
        .map(|(s, r)| {
            let r = Rect { x0: r.x0 + dx, y0: r.y0 + dy, x1: r.x1 + dx, y1: r.y1 + dy };
            (s.name.clone(), s.kind, r)
        })
        .collect();
    let storey = Storey::from_rects(&tiles, EXTERIOR, INTERIOR, STOREY_HEIGHT);
    let topo = storey.topology();
    let room_of = |f: Option<usize>| f.and_then(|f| topo.room_face.iter().position(|r| *r == Some(f)));
    let beside = topo.sides.iter().map(|s| [room_of(s[0]), room_of(s[1])]).collect();
    let mut b = Builder { storey, topo, beside };

    // 1. What the program asked for.
    for &(x, y, kind) in &p.links {
        match kind {
            LinkKind::Door => b.door(x, y),
            LinkKind::Open => {
                if let Some(wall) = b.wall_between(x, y) {
                    let width = b.widest_gap(wall).min(3000);
                    if width >= 1200 && !b.joined(x, y) {
                        b.add(wall, OpeningKind::Passage, width, (0, 2300), Position::Middle);
                    }
                }
            }
            LinkKind::Near | LinkKind::Apart => {}
        }
    }
    for i in 0..p.n {
        if let Some(owner) = p.owner[i] {
            b.door(i, owner);
        }
        // Kitchen and dining get a door whenever they are side by side.
        for j in 0..p.n {
            if (p.kinds[i], p.kinds[j]) == (RoomKind::Kitchen, RoomKind::Dining) {
                b.door(i, j);
            }
        }
    }

    // 2. The front door, and whatever doors are still needed to reach rooms.
    if let Some(e) = entry {
        let pos = if p.kinds[e] == RoomKind::Hall { Position::Middle } else { Position::Corner };
        for wall in b.outside_walls(e, Some(p.street)) {
            if b.add(wall, OpeningKind::FrontDoor, 1000, (0, 2100), pos) {
                break;
            }
        }
        connect(&mut b, p, rects, e);
    }
    for i in (0..p.n).filter(|&i| p.kinds[i] == RoomKind::Garage) {
        for wall in p.sides[i].iter().flat_map(|&s| b.outside_walls(i, Some(s))).collect::<Vec<_>>() {
            let width = b.widest_gap(wall).min(if program.rooms[i].area_m2 > 28.0 { 4800 } else { 2600 });
            if width >= 2300 && b.add(wall, OpeningKind::GarageDoor, width, (0, 2200), Position::Middle) {
                break;
            }
        }
    }

    // 3. Windows, on the requested side first, then wherever there is room.
    for i in 0..p.n {
        let kind = p.kinds[i];
        if matches!(kind, RoomKind::Garage | RoomKind::Storage | RoomKind::Hall) {
            continue;
        }
        let size = window_size(kind);
        if !kind.rules().daylight {
            if let Some(&wall) = b.outside_walls(i, None).first() {
                b.add(wall, OpeningKind::Window, 600, size, Position::Middle);
            }
            continue;
        }
        let area = b.topo.room_face[i].map_or(0.0, |f| b.storey.net_area(&b.topo.faces[f]));
        let mut need = (area * 0.12 / size.1 as f64 * 1e6) as i32;
        let mut preferred = p.sides[i].first().copied();
        while need > 0 {
            let mut walls = b.outside_walls(i, preferred);
            if preferred.take().is_some() && walls.is_empty() {
                continue;
            }
            walls.sort_by_key(|&w| -b.widest_gap(w));
            let Some(&wall) = walls.first() else { break };
            let width = (need.max(900) + 99) / 100 * 100;
            let width = width.min(2400).min(b.widest_gap(wall));
            if width < 600 || !b.add(wall, OpeningKind::Window, width, size, Position::Middle) {
                break;
            }
            need -= width;
        }
    }

    Building { plot, setback: mm(program.plot.setback_m), street: program.street, storeys: vec![b.storey] }
}

/// Adds doors until every room can be reached from the entry, using doors that
/// already exist first and otherwise the best kind of room to come from.
fn connect(b: &mut Builder, p: &Problem, rects: &[Rect], entry: usize) {
    let rank = |i: usize| p.kinds[i].rules().pass_through;
    let mut reached = vec![false; p.n];
    reached[entry] = true;
    loop {
        // Follow existing doors.
        while let Some(j) = (0..p.n).find(|&j| {
            !reached[j] && (0..p.n).any(|i| reached[i] && rank(i).is_some() && b.joined(i, j))
        }) {
            reached[j] = true;
        }
        // Then open one new door, extending the circulation before the rest.
        let next = (0..p.n)
            .filter(|&i| reached[i] && rank(i).is_some())
            .flat_map(|i| (0..p.n).map(move |j| (i, j)))
            .filter(|&(i, j)| {
                !reached[j]
                    && p.owner[j].is_none()
                    && p.kinds[j] != RoomKind::Garage
                    && shared(&rects[i], &rects[j]).0 >= crate::search::DOOR_WALL
            })
            .min_by_key(|&(i, j)| (rank(j).is_none(), rank(i), rank(j)));
        let Some((i, j)) = next else { return };
        b.door(i, j);
        if !b.joined(i, j) {
            return;
        }
    }
}
