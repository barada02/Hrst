use hrst_doc::{Building, Side};
use hrst_geom::Part;
use resvg::tiny_skia;

type V3 = [f32; 3];
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    a.map(|v| v / l)
}

/// A bird's-eye view from the street, drawn by a small software rasteriser.
pub fn view_png(b: &Building, parts: &[Part], width: u32, height: u32) -> Result<Vec<u8>, String> {
    const AA: usize = 2;
    let (w, h) = (width as usize * AA, height as usize * AA);
    // Look in over the front, slightly from one corner.
    let from = match b.street {
        Side::South => [0.45, 1.35, 1.0],
        Side::North => [-0.45, 1.35, -1.0],
        Side::East => [1.0, 1.35, -0.45],
        Side::West => [-1.0, 1.35, 0.45],
    };
    let back = unit(from);
    let right = unit(cross([0.0, 1.0, 0.0], back));
    let up = cross(back, right);
    let size = ((b.plot.x1 - b.plot.x0) as f32).hypot((b.plot.y1 - b.plot.y0) as f32) / 1000.0;
    let eye = back.map(|v| v * size * 1.55);
    let focal = h as f32 * 1.6;
    let light = unit([0.5, 1.0, 0.35]);

    let mut color = vec![[0.93f32, 0.95, 0.97]; w * h];
    let mut depth = vec![0f32; w * h]; // 1 / distance; bigger is nearer
    // Opaque parts first, then glass blended over them.
    for glass in [false, true] {
        for p in parts.iter().filter(|p| (p.color[3] < 1.0) == glass) {
            for t in p.indices.chunks(3) {
                let n = p.normals[t[0] as usize];
                if dot(n, sub(eye, p.positions[t[0] as usize])) <= 0.0 {
                    continue;
                }
                let v = [0, 1, 2].map(|i| {
                    let d = sub(p.positions[t[i] as usize], eye);
                    let dist = -dot(d, back);
                    [w as f32 / 2.0 + dot(d, right) / dist * focal, h as f32 / 2.0 - dot(d, up) / dist * focal, 1.0 / dist]
                });
                let shade = 0.55 + 0.45 * dot(n, light).max(0.0) + 0.06 * n[0];
                let c = [0, 1, 2].map(|i| (p.color[i] * shade).min(1.0));
                let edge = |a: V3, b: V3, x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
                let area = edge(v[0], v[1], v[2][0], v[2][1]);
                if area.abs() < 1e-6 {
                    continue;
                }
                let range = |i: usize, max: usize| {
                    let lo = v.iter().map(|p| p[i]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
                    let hi = v.iter().map(|p| p[i]).fold(f32::MIN, f32::max).ceil().max(0.0) as usize;
                    lo..hi.min(max)
                };
                for y in range(1, h) {
                    for x in range(0, w) {
                        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                        let k = [
                            edge(v[1], v[2], fx, fy) / area,
                            edge(v[2], v[0], fx, fy) / area,
                            edge(v[0], v[1], fx, fy) / area,
                        ];
                        if k.iter().any(|&k| k < 0.0) {
                            continue;
                        }
                        let z = k[0] * v[0][2] + k[1] * v[1][2] + k[2] * v[2][2];
                        let i = y * w + x;
                        if z <= depth[i] {
                            continue;
                        }
                        if glass {
                            let a = p.color[3];
                            color[i] = [0, 1, 2].map(|j| color[i][j] * (1.0 - a) + c[j] * a);
                        } else {
                            color[i] = c;
                            depth[i] = z;
                        }
                    }
                }
            }
        }
    }

    let mut image = tiny_skia::Pixmap::new(width, height).ok_or("empty image")?;
    for (i, out) in image.data_mut().chunks_mut(4).enumerate() {
        let (x, y) = (i % width as usize * AA, i / width as usize * AA);
        for (j, o) in out.iter_mut().take(3).enumerate() {
            let sum: f32 = (0..AA * AA).map(|k| color[(y + k / AA) * w + x + k % AA][j]).sum();
            *o = (sum / (AA * AA) as f32 * 255.0).round() as u8;
        }
        out[3] = 255;
    }
    image.encode_png().map_err(|e| e.to_string())
}
