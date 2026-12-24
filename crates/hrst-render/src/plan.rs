use hrst_doc::*;
use hrst_geom::{room_color, wall_strip};
use resvg::{tiny_skia, usvg};
use std::fmt::Write;
use std::sync::LazyLock;

/// Draws one storey, north up. One pixel is 10 mm.
pub fn plan_svg(b: &Building, storey: usize) -> String {
    let s = &b.storeys[storey];
    let topo = s.topology();
    let plot = b.plot;
    let margin = 110.0;
    let px = |x: i32| (x - plot.x0) as f64 / 10.0 + margin;
    let py = |y: i32| (plot.y1 - y) as f64 / 10.0 + margin;
    let (w, h) = (px(plot.x1) + margin, py(plot.y0) + margin);
    let mut o = String::new();
    let rect = |o: &mut String, r: Rect, style: &str| {
        let (x, y) = (px(r.x0), py(r.y1));
        let (rw, rh) = ((r.x1 - r.x0) as f64 / 10.0, (r.y1 - r.y0) as f64 / 10.0);
        writeln!(o, r#"<rect x="{x:.1}" y="{y:.1}" width="{rw:.1}" height="{rh:.1}" {style}/>"#).unwrap();
    };

    writeln!(o, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}" font-family="Segoe UI, Arial, sans-serif" text-anchor="middle">"#).unwrap();
    writeln!(o, r#"<rect width="100%" height="100%" fill="white"/>"#).unwrap();
    rect(&mut o, plot, r##"fill="#eef2e8" stroke="#8a9a78" stroke-width="2" stroke-dasharray="14 8""##);

    for (room, face) in s.rooms.iter().zip(&topo.room_face) {
        let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
        let points: Vec<String> = face.points.iter().map(|p| format!("{:.1},{:.1}", px(p.x), py(p.y))).collect();
        let c = room_color(room.kind).map(|v| ((v * 0.55 + 0.45) * 255.0) as u8);
        writeln!(o, r#"<polygon points="{}" fill="rgb({},{},{})"/>"#, points.join(" "), c[0], c[1], c[2]).unwrap();
    }
    for wall in &s.walls {
        let t = wall.thickness / 2;
        if let Some(r) = wall_strip(s, wall, -t, s.wall_len(wall) as i32 + t, wall.thickness) {
            rect(&mut o, r, r##"fill="#2b2b2b""##);
        }
    }
    for op in &s.openings {
        let Some(wi) = s.wall_index(op.wall) else { continue };
        let wall = &s.walls[wi];
        let Some(gap) = wall_strip(s, wall, op.offset, op.offset + op.width, wall.thickness) else { continue };
        rect(&mut o, gap, r#"fill="white""#);
        if let OpeningKind::Window | OpeningKind::GarageDoor = op.kind {
            let color = if op.kind == OpeningKind::Window { "#2f7fb8" } else { "#777" };
            rect(&mut o, gap, &format!(r#"fill="none" stroke="{color}" stroke-width="2""#));
            let mid = wall_strip(s, wall, op.offset, op.offset + op.width, 0).unwrap();
            writeln!(o, r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{color}" stroke-width="2"/>"#,
                px(mid.x0), py(mid.y0), px(mid.x1), py(mid.y1)).unwrap();
        }
        if let OpeningKind::Door | OpeningKind::FrontDoor = op.kind {
            // Doors open into the more private side, front doors open inwards.
            let kind = |f: Option<usize>| {
                f.and_then(|f| topo.room_face.iter().position(|r| *r == Some(f))).map(|r| s.rooms[r].kind)
            };
            let privacy = |k: Option<RoomKind>| k.map_or(-1, |k| k.rules().pass_through.map_or(99, i32::from));
            let left = privacy(kind(topo.sides[wi][0])) >= privacy(kind(topo.sides[wi][1]));
            let (a, b) = s.ends(wall);
            let len = s.wall_len(wall);
            let (ux, uy) = ((b.x - a.x) as f64 / len, (b.y - a.y) as f64 / len);
            let (nx, ny) = if left { (-uy, ux) } else { (uy, -ux) };
            let at = |along: f64, out: f64| {
                let (x, y) = (a.x as f64 + ux * along + nx * out, a.y as f64 + uy * along + ny * out);
                (px(x.round() as i32), py(y.round() as i32))
            };
            let (start, width) = (op.offset as f64, op.width as f64);
            let (hinge, open, shut) = (at(start, 0.0), at(start, width), at(start + width, 0.0));
            // With y flipped on screen, a left-hand door sweeps clockwise.
            writeln!(o, r##"<path d="M{:.1} {:.1} L{:.1} {:.1} A{r:.1} {r:.1} 0 0 {} {:.1} {:.1}" fill="none" stroke="#8a5a2b" stroke-width="2.5"/>"##,
                hinge.0, hinge.1, open.0, open.1, left as u8, shut.0, shut.1, r = width / 10.0).unwrap();
        }
    }
    for (room, face) in s.rooms.iter().zip(&topo.room_face) {
        let Some(face) = face.map(|f| &topo.faces[f]) else { continue };
        let (nw, nh) = s.net_size(face);
        let (x, y) = (px(room.anchor.x), py(room.anchor.y));
        let turned = nh > nw && nw < 1700;
        let (along, across) = if turned { (nh, nw) } else { (nw, nh) };
        let chars = room.name.chars().count().max(7) as f64;
        let size = (along as f64 / 10.0 / chars / 0.62).min(across as f64 / 10.0 / 2.8).clamp(9.0, 27.0);
        let spin = if turned { format!(r#" transform="rotate(-90 {x:.1} {y:.1})""#) } else { String::new() };
        writeln!(o, r##"<g fill="#222"{spin}><text x="{x:.1}" y="{:.1}" font-size="{size:.1}" font-weight="600">{}</text><text x="{x:.1}" y="{:.1}" font-size="{:.1}">{:.1} m²</text></g>"##,
            y - size * 0.1, escape(&room.name), y + size, size * 0.85, s.net_area(face)).unwrap();
    }

    let house = s.bounds();
    let m = |v: i32| v as f64 / 1000.0;
    let (cx, cy) = (w / 2.0, h / 2.0);
    writeln!(o, r##"<g fill="#444" font-size="22">"##).unwrap();
    writeln!(o, r#"<text x="{:.1}" y="{:.1}">{:.2} m</text>"#, px((house.x0 + house.x1) / 2), py(house.y1) - 12.0, m(house.x1 - house.x0)).unwrap();
    let (dx, dy) = (px(house.x0) - 12.0, py((house.y0 + house.y1) / 2));
    writeln!(o, r#"<text x="{dx:.1}" y="{dy:.1}" transform="rotate(-90 {dx:.1} {dy:.1})">{:.2} m</text>"#, m(house.y1 - house.y0)).unwrap();
    let (sx, sy, spin) = match b.street {
        Side::South => (cx, h - 60.0, 0),
        Side::North => (cx, 70.0, 0),
        Side::East => (w - 60.0, cy, 90),
        Side::West => (60.0, cy, -90),
    };
    writeln!(o, r#"<text x="{sx:.1}" y="{sy:.1}" font-weight="600" letter-spacing="6" transform="rotate({spin} {sx:.1} {sy:.1})">STREET</text>"#).unwrap();
    writeln!(o, r##"</g><g transform="translate({:.1} 55)"><path d="M0 -34 L12 14 L0 5 L-12 14 Z" fill="#444"/><text y="38" font-size="20" fill="#444">N</text></g></svg>"##, w - 55.0).unwrap();
    o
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
