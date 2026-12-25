//! The app's icon: a white house on a tile of fired clay. The window draws it
//! when it opens, and `build.rs` puts it into the .exe.

/// The icon as rows of RGBA pixels, from the top down.
pub fn draw(size: u32) -> Vec<u8> {
    // Every pixel is the average of a few points, which keeps the edges smooth.
    const POINTS: u32 = 4;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for i in 0..size * size {
        let mut sum = [0u32; 4];
        for p in 0..POINTS * POINTS {
            // From -1 to 1 across the tile, y pointing down.
            let at = |cell: u32, part: u32| {
                (cell as f32 + (part as f32 + 0.5) / POINTS as f32) / size as f32 * 2.0 - 1.0
            };
            let [r, g, b, a] = colour(at(i % size, p % POINTS), at(i / size, p / POINTS));
            // Clear points have no colour to add.
            sum = [sum[0] + r * a, sum[1] + g * a, sum[2] + b * a, sum[3] + a];
        }
        let [r, g, b, a] = sum;
        let solid = a.max(1);
        rgba.extend([r / solid, g / solid, b / solid, a / (POINTS * POINTS)].map(|v| v as u8));
    }
    rgba
}

fn colour(x: f32, y: f32) -> [u32; 4] {
    let x = x.abs();
    let tile = (x - 0.62).max(0.0).hypot((y.abs() - 0.62).max(0.0)) < 0.34;
    let roof = y < -0.02 && x < (y + 0.62) * 1.1;
    let body = (-0.02..0.56).contains(&y) && x < 0.46;
    let door = y > 0.14 && x < 0.13;
    match (tile, (roof || body) && !door) {
        (false, _) => [0; 4],
        (true, true) => [255, 250, 244, 255],
        (true, false) => [228, 128, 82, 255],
    }
}
