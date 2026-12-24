//! Turns a building into 3D meshes.
//!
//! Buildings here have only right angles, so solids are built on a compressed
//! grid: take every coordinate where something starts or ends, mark which
//! cells are solid, and emit a face wherever solid meets empty. Cutting doors
//! and windows out of walls is then exact and cannot fail. Angled walls will
//! need another method; `build` refuses them rather than drawing them wrong.

use hrst_doc::*;

/// Triangles of one material. Metres, y up, north towards -z (as in glTF).
#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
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
    let centre = ((b.plot.x0 + b.plot.x1) / 2, (b.plot.y0 + b.plot.y1) / 2);
    let mut parts = vec![solid("Plot", [0.60, 0.70, 0.50, 1.0], centre, &[block(b.plot, -300, -200)], |_| true)];
    let mut floor = 0;
    for s in &b.storeys {
        let topo = s.topology();
        let mut walls = vec![];
        let mut holes: Vec<Vec<Block>> = vec![];
        let (mut glass, mut doors, mut front) = (vec![], vec![], vec![]);
        for w in &s.walls {
            let angled = || format!("wall {} is not along x or y, which is not supported yet", w.id);
            let len = s.wall_len(w) as i32;
            // Run past the ends by half the thickness so corners are filled.
            let t = w.thickness / 2;
            walls.push(block(wall_strip(s, w, -t, len + t, w.thickness).ok_or_else(angled)?, floor, floor + s.height));
            let mut mine = vec![];
            for o in s.openings.iter().filter(|o| o.wall == w.id) {
                let at = |t: i32| wall_strip(s, w, o.offset, o.offset + o.width, t).unwrap();
                let (z0, z1) = (floor + o.sill, floor + o.sill + o.height);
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
        for (room, face) in s.rooms.iter().zip(&topo.room_face) {
            let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
            let mut cuts = vec![block(face_bounds(face), floor, floor + 15)];
            cuts.extend(walls.iter().map(|w| [w[0], w[1], [floor, floor + 15]]));
            parts.push(solid(&room.name, room_color(room.kind), centre, &cuts, |c| {
                face.contains(Point { x: c[0], y: c[1] }) && !in_wall(c)
            }));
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

    let mut part = Part { name: name.into(), color, positions: vec![], normals: vec![], indices: vec![] };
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
