//! Pictures of a building, made without a GPU: a floor plan and a 3D view.

mod plan;
mod view;

pub use plan::{Color, MARGIN, Mark, plan_marks, plan_png, plan_svg};
pub use view::view_png;

use resvg::tiny_skia;

/// Packs RGBA pixels into a PNG file. The picture is taken to be opaque.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut image = tiny_skia::Pixmap::new(width, height).ok_or("empty image")?;
    if image.data().len() != rgba.len() {
        return Err(format!("{} bytes do not make a {width} x {height} picture", rgba.len()));
    }
    for (out, pixel) in image.data_mut().chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        out[..3].copy_from_slice(&pixel[..3]);
        out[3] = 255;
    }
    image.encode_png().map_err(|e| e.to_string())
}
