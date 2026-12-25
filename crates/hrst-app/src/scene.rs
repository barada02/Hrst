//! What the 3D view shows, as plain numbers ready for the graphics card, and
//! which room a line of sight hits.

use crate::camera::{V3, add, cross, dot, scale, sub};
use hrst_doc::*;
use hrst_geom::{Part, room_color};

/// Numbers per corner: position 3, normal 3, colour 4, room 1.
pub const CORNER: usize = 11;

#[derive(Default)]
pub struct Mesh {
    pub corners: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Mesh {
    fn add(&mut self, part: &Part) {
        let base = (self.corners.len() / CORNER) as u32;
        let room = part.room.map_or(-1.0, |i| i as f32);
        // Light adds up in linear colours; ours are the way screens store them.
        let [r, g, b, a] = part.color;
        let color = [r.powf(2.2), g.powf(2.2), b.powf(2.2), a];
        for (p, n) in part.positions.iter().zip(&part.normals) {
            self.corners.extend(p.iter().chain(n).chain(&color).chain(&[room]));
        }
        self.indices.extend(part.indices.iter().map(|i| base + i));
    }
}

/// Everything there is to draw.
#[derive(Default)]
pub struct Scene {
    pub solid: Mesh,
    pub glass: Mesh,
    /// Pairs of points, three numbers each.
    pub lines: Vec<f32>,
    /// Size of the plot in metres, east-west and north-south.
    pub plot: [f32; 2],
}

fn plot_size(plot: &Rect) -> [f32; 2] {
    [(plot.x1 - plot.x0) as f32 / 1000.0, (plot.y1 - plot.y0) as f32 / 1000.0]
}

/// A house in 3D, together with what is needed to click on it.
pub struct House {
    pub scene: Scene,
    pub labels: Vec<Label>,
    parts: Vec<Part>,
    topo: Topology,
    /// The middle of the plot in mm, which is the origin of the 3D space.
    centre: [f32; 2],
}

pub struct Label {
    pub room: usize,
    pub at: V3,
    pub name: String,
    pub area: f64,
}

impl House {
    /// `cut`: how much of the walls to show, in mm.
    pub fn new(b: &Building, cut: i32) -> Result<House, String> {
        let parts = hrst_geom::build_cut(b, cut)?;
        let mut scene = Scene { plot: plot_size(&b.plot), ..Scene::default() };
        for part in &parts {
            if part.color[3] < 1.0 { scene.glass.add(part) } else { scene.solid.add(part) }
            // Floors and the slab end inside the walls; lines there would only be noise.
            if part.room.is_none() && part.name != "Slab" {
                scene.lines.extend(hrst_geom::edges(part).iter().flatten().flatten());
            }
        }

        let s = b.storeys.first().ok_or("the building has no storeys")?;
        let topo = s.topology();
        let centre = [(b.plot.x0 + b.plot.x1) as f32 / 2.0, (b.plot.y0 + b.plot.y1) as f32 / 2.0];
        let mut labels = vec![];
        for (room, (r, face)) in s.rooms.iter().zip(&topo.room_face).enumerate() {
            let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
            let at = [(r.anchor.x as f32 - centre[0]) / 1000.0, 0.02, -(r.anchor.y as f32 - centre[1]) / 1000.0];
            labels.push(Label { room, at, name: r.name.clone(), area: s.net_area(face) });
        }
        Ok(House { scene, labels, parts, topo, centre })
    }

    /// The room someone means when they point along `ray`.
    pub fn pick(&self, eye: V3, ray: V3) -> Option<usize> {
        let mut nearest: Option<(f32, V3)> = None;
        // You look through glass, not at it.
        for part in self.parts.iter().filter(|p| p.color[3] >= 1.0) {
            for t in part.indices.chunks_exact(3) {
                let normal = part.normals[t[0] as usize];
                if dot(normal, ray) >= 0.0 {
                    continue;
                }
                let corners = [0, 1, 2].map(|i| part.positions[t[i] as usize]);
                if let Some(far) = hit(eye, ray, corners).filter(|&far| nearest.is_none_or(|(n, _)| far < n)) {
                    nearest = Some((far, normal));
                }
            }
        }
        let (far, normal) = nearest?;
        let spot = add(eye, scale(ray, far));
        // A wall belongs to the room on the side we see. From outside, to the
        // room behind it.
        self.room_at(add(spot, scale(normal, 0.05))).or_else(|| self.room_at(sub(spot, scale(normal, 0.4))))
    }

    fn room_at(&self, spot: V3) -> Option<usize> {
        let mm = |v: f32| (v * 1000.0) as i32;
        let p = Point { x: mm(spot[0]) + self.centre[0] as i32, y: mm(-spot[2]) + self.centre[1] as i32 };
        let face = self.topo.faces.iter().position(|f| f.contains(p))?;
        self.topo.room_face.iter().position(|f| *f == Some(face))
    }
}

/// How far along the ray it meets a triangle (Möller and Trumbore's method).
fn hit(eye: V3, ray: V3, [a, b, c]: [V3; 3]) -> Option<f32> {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let p = cross(ray, ac);
    let det = dot(ab, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let from = sub(eye, a);
    let u = dot(from, p) / det;
    let q = cross(from, ab);
    let v = dot(ray, q) / det;
    let far = dot(ac, q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
}

/// Rooms as low coloured blocks, for showing how a layout was found.
/// `rects` are in mm on the plot, as [x0, y0, x1, y1].
pub fn blocks(plot: &Rect, kinds: &[RoomKind], rects: &[[f32; 4]]) -> Scene {
    let centre = [(plot.x0 + plot.x1) as f32 / 2.0, (plot.y0 + plot.y1) as f32 / 2.0];
    let mut scene = Scene { plot: plot_size(plot), ..Scene::default() };
    let whole = [plot.x0 as f32, plot.y0 as f32, plot.x1 as f32, plot.y1 as f32];
    let ground = slab(whole, centre, -0.3, -0.2, [0.60, 0.70, 0.50, 1.0]);
    scene.solid.add(&ground);
    scene.lines.extend(hrst_geom::edges(&ground).iter().flatten().flatten());
    for (kind, r) in kinds.iter().zip(rects) {
        // A small gap keeps neighbours apart.
        let r = [r[0] + 30.0, r[1] + 30.0, r[2] - 30.0, r[3] - 30.0];
        if r[0] < r[2] && r[1] < r[3] {
            scene.solid.add(&slab(r, centre, -0.2, 0.25, room_color(*kind)));
        }
    }
    scene
}

/// A box. `r` in mm on the plot, heights in metres.
fn slab(r: [f32; 4], centre: [f32; 2], low: f32, high: f32, color: [f32; 4]) -> Part {
    let x = |mm: f32| (mm - centre[0]) / 1000.0;
    let z = |mm: f32| -(mm - centre[1]) / 1000.0;
    // North is -z, so the northern side has the smaller z.
    let (lo, hi) = ([x(r[0]), low, z(r[3])], [x(r[2]), high, z(r[1])]);
    let mut part =
        Part { name: String::new(), room: None, color, positions: vec![], normals: vec![], indices: vec![] };
    for axis in 0..3 {
        for up in [false, true] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |du: bool, dv: bool| {
                let mut p = [0.0; 3];
                p[axis] = if up { hi[axis] } else { lo[axis] };
                p[u] = if du { hi[u] } else { lo[u] };
                p[v] = if dv { hi[v] } else { lo[v] };
                p
            };
            let mut quad = [corner(false, false), corner(true, false), corner(true, true), corner(false, true)];
            if !up {
                quad.reverse();
            }
            let mut normal = [0.0; 3];
            normal[axis] = if up { 1.0 } else { -1.0 };
            let base = part.positions.len() as u32;
            part.positions.extend(quad);
            part.normals.extend([normal; 4]);
            part.indices.extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
        }
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::unit;

    /// A living room in the west and a bedroom in the east, with a wall between.
    fn building() -> Building {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        let s = Storey::from_rects(
            &[
                ("West".into(), RoomKind::Living, r(1000, 1000, 5000, 4000)),
                ("East".into(), RoomKind::Bedroom, r(5000, 1000, 8000, 4000)),
            ],
            300,
            120,
            2700,
        );
        Building { plot: r(0, 0, 9000, 5000), setback: 500, street: Side::South, storeys: vec![s] }
    }

    fn look(from: V3, at: V3) -> Option<usize> {
        House::new(&building(), 2700).unwrap().pick(from, unit(sub(at, from)))
    }

    #[test]
    fn picks_the_room_that_is_meant() {
        // The middle of the plot is at 4500, 2500.
        let (west, east) = ([-1.5, 0.0, 0.0], [2.0, 0.0, 0.0]);
        assert_eq!(look([-1.5, 20.0, 0.1], west), Some(0));
        assert_eq!(look([2.0, 20.0, 0.1], east), Some(1));
        // The wall between them, at x = 0.5, seen from either side.
        assert_eq!(look([-2.0, 4.0, 0.0], [0.45, 1.0, 0.0]), Some(0));
        assert_eq!(look([3.0, 4.0, 0.0], [0.55, 1.0, 0.0]), Some(1));
        // An outside wall from the street, the garden, and the sky.
        assert_eq!(look([2.0, 2.0, 12.0], [2.0, 1.0, 1.65]), Some(1));
        assert_eq!(look([4.4, 9.0, 2.3], [4.4, -0.2, 2.3]), None);
        assert_eq!(look([0.0, 5.0, 0.0], [0.0, 9.0, 0.0]), None);
    }

    #[test]
    fn the_numbers_add_up() {
        let house = House::new(&building(), 1200).unwrap();
        let scene = &house.scene;
        for mesh in [&scene.solid, &scene.glass] {
            assert_eq!(mesh.corners.len() % CORNER, 0);
            let count = (mesh.corners.len() / CORNER) as u32;
            assert!(mesh.indices.iter().all(|&i| i < count));
        }
        assert!(scene.lines.len().is_multiple_of(6) && !scene.lines.is_empty() && scene.plot == [9.0, 5.0]);
        assert_eq!(house.labels.len(), 2);
        assert!((house.labels[0].at[0] + 1.5).abs() < 1e-4);
    }

    #[test]
    fn blocks_face_outwards() {
        let part = slab([0.0, 0.0, 2000.0, 1000.0], [500.0, 500.0], 0.0, 0.5, [1.0; 4]);
        for t in part.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| part.positions[t[i] as usize]);
            assert!(dot(cross(sub(b, a), sub(c, a)), part.normals[t[0] as usize]) > 0.0);
        }
        let plot = Rect { x0: 0, y0: 0, x1: 9000, y1: 5000 };
        let scene = blocks(&plot, &[RoomKind::Living, RoomKind::Hall], &[[0.0, 0.0, 4000.0, 3000.0], [0.0; 4]]);
        // The plot and one room; a room without a size is left out.
        assert_eq!(scene.solid.indices.len(), 2 * 36);
    }
}
