//! Turns a building into 3D meshes.
//!
//! Buildings here have only right angles, so solids are built on a compressed
//! grid: take every coordinate where something starts or ends, mark which
//! cells are solid, and emit a face wherever solid meets empty. Cutting doors
//! and windows out of walls is then exact and cannot fail. Angled walls will
//! need another method; `build` refuses them rather than drawing them wrong.

mod glb;
pub use glb::to_glb;

use hrst_doc::*;
use std::collections::BTreeMap;

/// Triangles of one material. Metres, y up, north towards -z (as in glTF).
/// Every four vertices are one rectangle.
#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    /// The room this is the floor of, as an index into `Storey::rooms`.
    pub room: Option<usize>,
    pub color: [f32; 4],
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

/// A box in mm: [min, max] for x, y, z, with z up.
type Block = [[i32; 2]; 3];

fn block(r: Rect, z0: i32, z1: i32) -> Block {
    [[r.x0, r.x1], [r.y0, r.y1], [z0, z1]]
}

pub fn room_color(kind: RoomKind) -> [f32; 4] {
    use RoomKind::*;
    let [r, g, b] = match kind {
        Living => [0.87, 0.74, 0.56],
        Dining => [0.90, 0.79, 0.60],
        Kitchen => [0.93, 0.85, 0.66],
        Bedroom => [0.72, 0.78, 0.88],
        Study => [0.77, 0.74, 0.88],
        Bathroom | Wc => [0.66, 0.85, 0.85],
        Hall => [0.90, 0.88, 0.84],
        Utility | Storage => [0.80, 0.82, 0.76],
        Garage => [0.72, 0.72, 0.72],
        Prayer => [0.95, 0.80, 0.72],
    };
    [r, g, b, 1.0]
}

/// The strip of floor a stretch of wall covers, `lo..hi` measured from its
/// `a` end. Only for walls along x or y.
pub fn wall_strip(s: &Storey, w: &Wall, lo: i32, hi: i32, thickness: i32) -> Option<Rect> {
    let (a, b) = s.ends(w);
    let t = thickness / 2;
    let (dx, dy) = ((b.x - a.x).signum(), (b.y - a.y).signum());
    if (dx == 0) == (dy == 0) {
        return None;
    }
    let (p, q) = ((a.x + dx * lo, a.y + dy * lo), (a.x + dx * hi, a.y + dy * hi));
    let (ex, ey) = if dx != 0 { (0, t) } else { (t, 0) };
    Some(Rect {
        x0: p.0.min(q.0) - ex,
        x1: p.0.max(q.0) + ex,
        y0: p.1.min(q.1) - ey,
        y1: p.1.max(q.1) + ey,
    })
}

/// Meshes the roofless building, so the rooms can be seen from above.
pub fn build(b: &Building) -> Result<Vec<Part>, String> {
    build_cut(b, i32::MAX)
}

/// Like [`build`], with everything higher than `cut` mm above the floor cut off.
pub fn build_cut(b: &Building, cut: i32) -> Result<Vec<Part>, String> {
    let centre = ((b.plot.x0 + b.plot.x1) / 2, (b.plot.y0 + b.plot.y1) / 2);
    let mut parts = vec![solid("Plot", [0.60, 0.70, 0.50, 1.0], centre, &[block(b.plot, -300, -200)], |_| true)];
    let mut floor = 0;
    for s in &b.storeys {
        let topo = s.topology();
        let top = floor + s.height.min(cut).max(1);
        let mut walls = vec![];
        let mut holes: Vec<Vec<Block>> = vec![];
        let (mut glass, mut doors, mut front) = (vec![], vec![], vec![]);
        for w in &s.walls {
            let angled = || format!("wall {} is not along x or y, which is not supported yet", w.id);
            let len = s.wall_len(w) as i32;
            // Run past the ends by half the thickness so corners are filled.
            let t = w.thickness / 2;
            walls.push(block(wall_strip(s, w, -t, len + t, w.thickness).ok_or_else(angled)?, floor, top));
            let mut mine = vec![];
            for o in s.openings.iter().filter(|o| o.wall == w.id) {
                let at = |t: i32| wall_strip(s, w, o.offset, o.offset + o.width, t).unwrap();
                let (z0, z1) = (floor + o.sill, (floor + o.sill + o.height).min(top));
                if z0 >= z1 {
                    continue;
                }
                mine.push(block(at(w.thickness), z0, z1));
                match o.kind {
                    OpeningKind::Window => glass.push(block(at(30), z0, z1)),
                    OpeningKind::Door => doors.push(block(at(40), z0, z1)),
                    OpeningKind::FrontDoor | OpeningKind::GarageDoor => front.push(block(at(60), z0, z1)),
                    OpeningKind::Passage => {}
                }
            }
            holes.push(mine);
        }

        let in_wall = |c: [i32; 3]| walls.iter().any(|w| inside(w, c));
        let all: Vec<Block> = walls.iter().copied().chain(holes.iter().flatten().copied()).collect();
        let mut wall_part = solid("Walls", [0.95, 0.94, 0.92, 1.0], centre, &all, |c| {
            walls.iter().zip(&holes).any(|(w, h)| inside(w, c) && !h.iter().any(|h| inside(h, c)))
        });
        wall_part.name = format!("{} walls", s.name);
        parts.push(wall_part);

        // A slab under everything, then a finish in each room.
        let outline: Vec<Block> = walls
            .iter()
            .map(|w| [w[0], w[1], [floor - 200, floor]])
            .chain(topo.faces.iter().map(|f| block(face_bounds(f), floor - 200, floor)))
            .collect();
        parts.push(solid("Slab", [0.70, 0.69, 0.67, 1.0], centre, &outline, |c| {
            in_wall([c[0], c[1], floor + 1]) || topo.faces.iter().any(|f| f.contains(Point { x: c[0], y: c[1] }))
        }));
        for (i, (room, face)) in s.rooms.iter().zip(&topo.room_face).enumerate() {
            let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
            let mut cuts = vec![block(face_bounds(face), floor, floor + 15)];
            cuts.extend(walls.iter().map(|w| [w[0], w[1], [floor, floor + 15]]));
            let finish = solid(&room.name, room_color(room.kind), centre, &cuts, |c| {
                face.contains(Point { x: c[0], y: c[1] }) && !in_wall(c)
            });
            parts.push(Part { room: Some(i), ..finish });
        }
        for (name, color, blocks) in [
            ("Doors", [0.62, 0.42, 0.26, 1.0], &doors),
            ("Outside doors", [0.24, 0.33, 0.42, 1.0], &front),
            ("Glass", [0.55, 0.78, 0.90, 0.45], &glass),
        ] {
            if !blocks.is_empty() {
                parts.push(solid(name, color, centre, blocks, |c| blocks.iter().any(|b| inside(b, c))));
            }
        }
        floor += s.height + 300;
    }
    Ok(parts)
}

fn inside(b: &Block, c: [i32; 3]) -> bool {
    (0..3).all(|i| c[i] >= b[i][0] && c[i] < b[i][1])
}

fn face_bounds(f: &Face) -> Rect {
    let xs = f.points.iter().map(|p| p.x);
    let ys = f.points.iter().map(|p| p.y);
    Rect {
        x0: xs.clone().min().unwrap(),
        x1: xs.max().unwrap(),
        y0: ys.clone().min().unwrap(),
        y1: ys.max().unwrap(),
    }
}

/// Meshes the region where `filled` holds. `cuts` must include every
/// coordinate at which `filled` can change.
fn solid(name: &str, color: [f32; 4], centre: (i32, i32), cuts: &[Block], filled: impl Fn([i32; 3]) -> bool) -> Part {
    let axis = |i: usize| {
        let mut v: Vec<i32> = cuts.iter().flat_map(|b| b[i]).collect();
        v.sort();
        v.dedup();
        v
    };
    let g = [axis(0), axis(1), axis(2)];
    let n = [0, 1, 2].map(|i| g[i].len() - 1);
    let at = |c: [usize; 3]| (c[2] * n[1] + c[1]) * n[0] + c[0];
    let mut full = vec![false; n[0] * n[1] * n[2]];
    for z in 0..n[2] {
        for y in 0..n[1] {
            for x in 0..n[0] {
                let c = [x, y, z];
                full[at(c)] = filled([0, 1, 2].map(|i| (g[i][c[i]] + g[i][c[i] + 1]).div_euclid(2)));
            }
        }
    }

    let mut part =
        Part { name: name.into(), room: None, color, positions: vec![], normals: vec![], indices: vec![] };
    let world = |p: [i32; 3]| {
        [(p[0] - centre.0) as f32 / 1e3, p[2] as f32 / 1e3, -(p[1] - centre.1) as f32 / 1e3]
    };
    for i in 0..full.len() {
        if !full[i] {
            continue;
        }
        let c = [i % n[0], i / n[0] % n[1], i / n[0] / n[1]];
        for d in 0..3 {
            for up in [false, true] {
                let mut other = c;
                let edge = if up { c[d] + 1 == n[d] } else { c[d] == 0 };
                if !edge {
                    other[d] = if up { c[d] + 1 } else { c[d] - 1 };
                    if full[at(other)] {
                        continue;
                    }
                }
                let (u, v) = ((d + 1) % 3, (d + 2) % 3);
                let corner = |du: usize, dv: usize| {
                    let mut p = [0; 3];
                    p[d] = g[d][c[d] + up as usize];
                    p[u] = g[u][c[u] + du];
                    p[v] = g[v][c[v] + dv];
                    world(p)
                };
                let mut quad = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
                if !up {
                    quad.reverse();
                }
                let s = if up { 1.0 } else { -1.0 };
                let normal = [[s, 0.0, 0.0], [0.0, 0.0, -s], [0.0, s, 0.0]][d];
                let base = part.positions.len() as u32;
                part.positions.extend(quad);
                part.normals.extend([normal; 4]);
                part.indices.extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
            }
        }
    }
    part
}

/// The lines along which a part's surface bends, for drawing crisp outlines.
pub fn edges(part: &Part) -> Vec<[[f32; 3]; 2]> {
    // Rectangles lie on one grid, so neighbours always share a whole side.
    let key = |p: [f32; 3]| p.map(|v| (v * 1000.0).round() as i32);
    let mut sides: BTreeMap<[[i32; 3]; 2], ([[f32; 3]; 2], [f32; 3], bool)> = BTreeMap::new();
    for (corners, normals) in part.positions.chunks_exact(4).zip(part.normals.chunks_exact(4)) {
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let mut ends = [key(a), key(b)];
            ends.sort();
            sides
                .entry(ends)
                .and_modify(|(_, normal, bends)| *bends |= *normal != normals[0])
                .or_insert(([a, b], normals[0], false));
        }
    }
    sides.into_values().filter(|(_, _, bends)| *bends).map(|(line, _, _)| line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sample() -> Building {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        let mut s = Storey::from_rects(
            &[
                ("A".into(), RoomKind::Living, r(1000, 1000, 5000, 4000)),
                ("B".into(), RoomKind::Bedroom, r(5000, 1000, 8000, 4000)),
            ],
            300,
            100,
            2700,
        );
        let topo = s.topology();
        let shared = (0..s.walls.len()).find(|&w| s.facing(&topo, w).is_none()).unwrap();
        let south = (0..s.walls.len()).find(|&w| s.facing(&topo, w) == Some(Side::South)).unwrap();
        for (w, kind, sill, height) in [(shared, OpeningKind::Door, 0, 2100), (south, OpeningKind::Window, 900, 1200)] {
            s.openings.push(Opening { id: w as u32 + 1, wall: s.walls[w].id, kind, offset: 1000, width: 900, sill, height });
        }
        Building { plot: r(0, 0, 9000, 5000), setback: 500, street: Side::South, storeys: vec![s] }
    }

    fn volume(p: &Part) -> f64 {
        p.indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|i| p.positions[t[i] as usize].map(f64::from));
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum()
    }

    #[test]
    fn wall_volume_is_exact() {
        let parts = build(&sample()).unwrap();
        let walls = parts.iter().find(|p| p.name == "Ground walls").unwrap();
        // Outer ring 7.3 x 3.3 minus 6.7 x 2.7, plus the 0.1 m partition.
        let plan = 7.3 * 3.3 - 6.7 * 2.7 + 0.1 * 2.7;
        let holes = 0.9 * 2.1 * 0.1 + 0.9 * 1.2 * 0.3;
        assert!((volume(walls) - (plan * 2.7 - holes)).abs() < 1e-3, "{}", volume(walls));
    }

    #[test]
    fn meshes_are_closed_and_face_outwards() {
        for p in build(&sample()).unwrap() {
            let mut edges: HashMap<_, i32> = HashMap::new();
            let key = |i: u32| p.positions[i as usize].map(|v| (v * 1000.0).round() as i32);
            for t in p.indices.chunks(3) {
                for k in 0..3 {
                    *edges.entry((key(t[k]), key(t[(k + 1) % 3]))).or_default() += 1;
                }
                let [a, b, c] = [0, 1, 2].map(|i| p.positions[t[i] as usize]);
                let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
                let cross =
                    [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let n = p.normals[t[0] as usize];
                assert!(cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2] > 0.0, "{}", p.name);
            }
            // Closed: every edge is used equally often in both directions.
            for ((a, b), count) in &edges {
                assert_eq!(edges.get(&(*b, *a)), Some(count), "open edge in {}", p.name);
            }
        }
    }

    #[test]
    fn cutting_lowers_walls_and_what_is_in_them() {
        let top = |parts: &[Part], name: &str| {
            let part = parts.iter().find(|p| p.name == name)?;
            part.positions.iter().map(|p| p[1]).reduce(f32::max)
        };
        let low = build_cut(&sample(), 1000).unwrap();
        assert_eq!((top(&low, "Ground walls"), top(&low, "Doors"), top(&low, "Glass")), (Some(1.0), Some(1.0), Some(1.0)));
        // Below the window sill there is no window left.
        let lower = build_cut(&sample(), 500).unwrap();
        assert_eq!((top(&lower, "Ground walls"), top(&lower, "Glass")), (Some(0.5), None));
        let rooms: Vec<_> = low.iter().filter_map(|p| p.room).collect();
        assert_eq!(rooms, [0, 1]);
    }

    #[test]
    fn outlines_follow_the_bends_only() {
        // A plain box, with an extra cut through the middle that must not show.
        let cuts: [Block; 2] = [[[0, 2000], [0, 1000], [0, 3000]], [[500, 2000], [0, 1000], [0, 3000]]];
        let part = solid("Box", [1.0; 4], (0, 0), &cuts, |_| true);
        let length: f32 = edges(&part)
            .iter()
            .map(|[a, b]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>())
            .sum();
        assert!((length - 4.0 * (2.0 + 1.0 + 3.0)).abs() < 1e-3, "{length}");
    }

    #[test]
    fn angled_walls_are_refused() {
        let mut b = sample();
        b.storeys[0].vertices[0].x -= 500;
        assert!(build(&b).is_err());
    }

    #[test]
    fn glb_is_well_formed() {
        let glb = to_glb(&build(&sample()).unwrap());
        let word = |i: usize| u32::from_le_bytes(glb[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!((&glb[..4], word(4), word(8)), (&b"glTF"[..], 2, glb.len()));
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + word(12)]).unwrap();
        let bin = 20 + word(12);
        assert_eq!(word(bin), json["buffers"][0]["byteLength"].as_u64().unwrap() as usize);
        assert_eq!(bin + 8 + word(bin), glb.len());
    }
}
