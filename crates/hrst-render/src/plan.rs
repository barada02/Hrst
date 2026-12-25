//! The floor plan. [`plan_marks`] says what to draw; the window paints those
//! marks itself, and [`plan_svg`] writes them to a file.

use hrst_doc::*;
use hrst_geom::{room_color, wall_strip};
use resvg::{tiny_skia, usvg};
use std::fmt::Write;
use std::sync::LazyLock;

/// Free paper around the plot, in mm.
pub const MARGIN: i32 = 1200;

pub type Color = [u8; 3];

const INK: Color = [43, 43, 43];
const NOTE: Color = [75, 78, 74];
const PAPER: Color = [255, 255, 255];

/// One thing to draw. Positions and sizes are in mm on the plot, north up.
#[derive(Clone, Debug)]
pub enum Mark {
    /// `room` is set on the floor of a room (an index into `Storey::rooms`).
    Fill { points: Vec<[f32; 2]>, color: Color, room: Option<usize> },
    Line { points: Vec<[f32; 2]>, color: Color, width: f32, dashed: bool },
    /// Centred on `at` and turned clockwise by `turn` degrees.
    Text { at: [f32; 2], text: String, size: f32, color: Color, bold: bool, turn: f32 },
}

fn at(p: Point) -> [f32; 2] {
    [p.x as f32, p.y as f32]
}

fn corners(r: Rect) -> Vec<[f32; 2]> {
    [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| at(Point { x, y })).to_vec()
}

fn fill(r: Rect, color: Color) -> Mark {
    Mark::Fill { points: corners(r), color, room: None }
}

fn outline(r: Rect, color: Color, width: f32, dashed: bool) -> Mark {
    let mut points = corners(r);
    points.push(points[0]);
    Mark::Line { points, color, width, dashed }
}

fn note(at: [f32; 2], text: String, size: f32, turn: f32) -> Mark {
    Mark::Text { at, text, size, color: NOTE, bold: false, turn }
}

/// Everything on the plan of one storey, in the order it must be drawn.
pub fn plan_marks(b: &Building, storey: usize) -> Vec<Mark> {
    let s = &b.storeys[storey];
    let topo = s.topology();
    let plot = b.plot;
    let mut o = vec![fill(plot, [238, 242, 232]), outline(plot, [138, 154, 120], 20.0, true)];

    for (i, (room, face)) in s.rooms.iter().zip(&topo.room_face).enumerate() {
        let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
        let c = room_color(room.kind).map(|v| ((v * 0.55 + 0.45) * 255.0) as u8);
        let points = face.points.iter().map(|&p| at(p)).collect();
        o.push(Mark::Fill { points, color: [c[0], c[1], c[2]], room: Some(i) });
    }
    for wall in &s.walls {
        let t = wall.thickness / 2;
        if let Some(r) = wall_strip(s, wall, -t, s.wall_len(wall) as i32 + t, wall.thickness) {
            o.push(fill(r, INK));
        }
    }
    for op in &s.openings {
        let Some(wi) = s.wall_index(op.wall) else { continue };
        let wall = &s.walls[wi];
        let strip = |thickness: i32| wall_strip(s, wall, op.offset, op.offset + op.width, thickness);
        let (Some(gap), Some(mid)) = (strip(wall.thickness), strip(0)) else { continue };
        o.push(fill(gap, PAPER));
        if let OpeningKind::Window | OpeningKind::GarageDoor = op.kind {
            let color = if op.kind == OpeningKind::Window { [47, 127, 184] } else { [119, 119, 119] };
            o.push(outline(gap, color, 20.0, false));
            let points = vec![[mid.x0 as f32, mid.y0 as f32], [mid.x1 as f32, mid.y1 as f32]];
            o.push(Mark::Line { points, color, width: 20.0, dashed: false });
        }
        if let OpeningKind::Door | OpeningKind::FrontDoor = op.kind {
            // Doors open into the more private side, front doors open inwards.
            let kind = |f: Option<usize>| {
                f.and_then(|f| topo.room_face.iter().position(|r| *r == Some(f))).map(|r| s.rooms[r].kind)
            };
            let privacy = |k: Option<RoomKind>| k.map_or(-1, |k| k.rules().pass_through.map_or(99, i32::from));
            let left = privacy(kind(topo.sides[wi][0])) >= privacy(kind(topo.sides[wi][1]));
            let (a, b) = s.ends(wall);
            let len = s.wall_len(wall) as f32;
            let (ux, uy) = ((b.x - a.x) as f32 / len, (b.y - a.y) as f32 / len);
            let (nx, ny) = if left { (-uy, ux) } else { (uy, -ux) };
            let to = |along: f32, out: f32| [a.x as f32 + ux * along + nx * out, a.y as f32 + uy * along + ny * out];
            // The leaf stands open at a right angle; the arc is its way to shut.
            let (start, width) = (op.offset as f32, op.width as f32);
            let swing = (0..=12).map(|i| {
                let (sin, cos) = (i as f32 / 12.0 * std::f32::consts::FRAC_PI_2).sin_cos();
                to(start + width * sin, width * cos)
            });
            let points = std::iter::once(to(start, 0.0)).chain(swing).collect();
            o.push(Mark::Line { points, color: [138, 90, 43], width: 25.0, dashed: false });
        }
    }
    for (room, face) in s.rooms.iter().zip(&topo.room_face) {
        let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
        let (nw, nh) = s.net_size(face);
        let turned = nh > nw && nw < 1700;
        let (along, across) = if turned { (nh as f32, nw as f32) } else { (nw as f32, nh as f32) };
        let chars = room.name.chars().count().max(7) as f32;
        let size = (along / chars / 0.62).min(across / 2.8).clamp(90.0, 270.0);
        let [x, y] = at(room.anchor);
        // The name sits just above the middle, the area below it.
        let place = |down: f32| if turned { [x + down, y] } else { [x, y - down] };
        let turn = if turned { -90.0 } else { 0.0 };
        let text = |down: f32, text: String, size: f32, bold: bool| Mark::Text {
            at: place(down), text, size, color: [34, 34, 34], bold, turn,
        };
        o.push(text(-0.45 * size, room.name.clone(), size, true));
        o.push(text(0.65 * size, format!("{:.1} m²", s.net_area(face)), size * 0.85, false));
    }

    // Outside sizes, with little strokes at the ends.
    let house = s.bounds();
    let metres = |v: i32| format!("{:.2} m", v as f64 / 1000.0);
    let (x0, y0, x1, y1) = (house.x0 as f32, house.y0 as f32, house.x1 as f32, house.y1 as f32);
    let (top, side) = (y1 + 300.0, x0 - 300.0);
    for line in [
        [[x0, top], [x1, top]],
        [[x0, top - 90.0], [x0, top + 90.0]],
        [[x1, top - 90.0], [x1, top + 90.0]],
        [[side, y0], [side, y1]],
        [[side - 90.0, y0], [side + 90.0, y0]],
        [[side - 90.0, y1], [side + 90.0, y1]],
    ] {
        o.push(Mark::Line { points: line.to_vec(), color: NOTE, width: 12.0, dashed: false });
    }
    o.push(note([(x0 + x1) / 2.0, top + 180.0], metres(house.x1 - house.x0), 210.0, 0.0));
    o.push(note([side - 180.0, (y0 + y1) / 2.0], metres(house.y1 - house.y0), 210.0, -90.0));

    let (px0, py0, px1, py1) = (plot.x0 as f32, plot.y0 as f32, plot.x1 as f32, plot.y1 as f32);
    let (cx, cy, off) = ((px0 + px1) / 2.0, (py0 + py1) / 2.0, MARGIN as f32 / 2.0);
    let (street, turn) = match b.street {
        Side::South => ([cx, py0 - off], 0.0),
        Side::North => ([cx, py1 + off], 0.0),
        Side::East => ([px1 + off, cy], 90.0),
        Side::West => ([px0 - off, cy], -90.0),
    };
    o.push(Mark::Text { at: street, text: "S T R E E T".into(), size: 230.0, color: NOTE, bold: true, turn });

    // Which way is north. The two halves keep each shape convex.
    let (nx, ny) = (px1 + off, py1 + off);
    for tip in [-1.0, 1.0] {
        let points = vec![[nx, ny + 420.0], [nx + tip * 130.0, ny - 60.0], [nx, ny + 40.0]];
        o.push(Mark::Fill { points, color: NOTE, room: None });
    }
    o.push(note([nx, ny - 220.0], "N".into(), 210.0, 0.0));
    o
}

/// The plan as a picture that can be scaled. One pixel is 10 mm.
pub fn plan_svg(b: &Building, storey: usize) -> String {
    let (left, top) = ((b.plot.x0 - MARGIN) as f32, (b.plot.y1 + MARGIN) as f32);
    let x = |p: &[f32; 2]| (p[0] - left) / 10.0;
    let y = |p: &[f32; 2]| (top - p[1]) / 10.0;
    let list = |points: &[[f32; 2]]| {
        points.iter().map(|p| format!("{:.1},{:.1}", x(p), y(p))).collect::<Vec<_>>().join(" ")
    };
    let rgb = |c: Color| format!("rgb({},{},{})", c[0], c[1], c[2]);
    let w = (b.plot.x1 - b.plot.x0 + 2 * MARGIN) / 10;
    let h = (b.plot.y1 - b.plot.y0 + 2 * MARGIN) / 10;

    let mut o = String::new();
    writeln!(o, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="Segoe UI, Arial, sans-serif" text-anchor="middle">"#).unwrap();
    writeln!(o, r#"<rect width="100%" height="100%" fill="{}"/>"#, rgb(PAPER)).unwrap();
    for mark in plan_marks(b, storey) {
        match mark {
            Mark::Fill { points, color, .. } => {
                writeln!(o, r#"<polygon points="{}" fill="{}"/>"#, list(&points), rgb(color)).unwrap();
            }
            Mark::Line { points, color, width, dashed } => {
                let dash = if dashed { r#" stroke-dasharray="14 8""# } else { "" };
                writeln!(
                    o,
                    r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="{:.1}"{dash}/>"#,
                    list(&points), rgb(color), width / 10.0
                )
                .unwrap();
            }
            Mark::Text { at, text, size, color, bold, turn } => {
                let (x, y, size) = (x(&at), y(&at), size / 10.0);
                let spin = if turn == 0.0 { String::new() } else { format!(r#" transform="rotate({turn} {x:.1} {y:.1})""#) };
                let weight = if bold { r#" font-weight="600""# } else { "" };
                // Letters stand on their line, so move them down to centre them.
                writeln!(
                    o,
                    r#"<text x="{x:.1}" y="{:.1}" font-size="{size:.1}" fill="{}"{weight}{spin}>{}</text>"#,
                    y + size * 0.35, rgb(color), escape(&text)
                )
                .unwrap();
            }
        }
    }
    o + "</svg>\n"
}

pub fn plan_png(b: &Building, storey: usize) -> Result<Vec<u8>, String> {
    // Loading the system's fonts is slow, so do it once.
    static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);
    let resolvers = usvg::Resolvers { font: &*FONTS, ..Default::default() };
    let tree = usvg::Tree::from_str(&plan_svg(b, storey), &usvg::Options::default(), &resolvers)
        .map_err(|e| e.to_string())?;
    let size = tree.size();
    // Keep the picture small enough to send to a model.
    let scale = (1400.0 / size.width().max(size.height())).min(1.0);
    let (w, h) = ((size.width() * scale).ceil() as u32, (size.height() * scale).ceil() as u32);
    let mut image = tiny_skia::Pixmap::new(w, h).ok_or("empty plan")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut image.as_mut());
    image.encode_png().map_err(|e| e.to_string())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Building {
        let r = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        let mut s = Storey::from_rects(
            &[
                ("A & <B>".into(), RoomKind::Living, r(1000, 1000, 5000, 4000)),
                ("Store".into(), RoomKind::Storage, r(5000, 1000, 6200, 4000)),
            ],
            300,
            120,
            2700,
        );
        let topo = s.topology();
        let shared = (0..s.walls.len()).find(|&w| s.facing(&topo, w).is_none()).unwrap();
        let wall = s.walls[shared].id;
        s.openings.push(Opening { id: 1, wall, kind: OpeningKind::Door, offset: 500, width: 800, sill: 0, height: 2100 });
        Building { plot: r(0, 0, 9000, 5000), setback: 500, street: Side::East, storeys: vec![s] }
    }

    #[test]
    fn marks_stay_on_the_paper() {
        let b = sample();
        let paper = |p: &[f32; 2]| {
            let m = MARGIN as f32;
            p[0] >= -m && p[0] <= 9000.0 + m && p[1] >= -m && p[1] <= 5000.0 + m
        };
        let marks = plan_marks(&b, 0);
        assert!(marks.iter().all(|m| match m {
            Mark::Fill { points, .. } | Mark::Line { points, .. } => points.iter().all(paper),
            Mark::Text { at, .. } => paper(at),
        }));
        let rooms = marks.iter().filter(|m| matches!(m, Mark::Fill { room: Some(_), .. })).count();
        assert_eq!(rooms, 2);
    }

    #[test]
    fn a_door_swings_from_open_to_shut() {
        let marks = plan_marks(&sample(), 0);
        let door = marks.iter().find_map(|m| match m {
            Mark::Line { points, .. } if points.len() == 14 => Some(points),
            _ => None,
        });
        let door = door.unwrap();
        let distance = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        // Hinge first; the edge of the leaf always stays one door width away.
        assert!(door[1..].iter().all(|&p| (distance(door[0], p) - 800.0).abs() < 0.5), "{door:?}");
        // It opens into the store (east of the wall) and ends on the wall.
        assert!(door[1][0] > 5700.0 && (door[13][0] - 5000.0).abs() < 0.5, "{door:?}");
    }

    #[test]
    fn names_cannot_break_the_file() {
        let svg = plan_svg(&sample(), 0);
        assert!(svg.contains("A &amp; &lt;B&gt;") && svg.trim_end().ends_with("</svg>"));
    }
}
