// Draws a house: sunlight with soft shadows, light from the sky, thin outlines.
// Colours are worked out in linear light and written the way screens store them.

struct Frame {
    camera: mat4x4<f32>,
    sun_camera: mat4x4<f32>,
    // xyz: where the camera is. w: how far the walls have risen, 0 to 1.
    eye: vec4<f32>,
    // xyz: the direction to the sun.
    sun: vec4<f32>,
    // x: the selected room. y: the room under the pointer. Below zero for none.
    marked: vec4<f32>,
    accent: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_edge: sampler_comparison;

const SHADOW_SIZE: f32 = 2048.0;

fn risen(p: vec3<f32>) -> vec3<f32> {
    // Floors stay where they are; everything above grows out of them.
    let floor_top = 0.02;
    if (p.y <= floor_top) {
        return p;
    }
    return vec3<f32>(p.x, floor_top + (p.y - floor_top) * frame.eye.w, p.z);
}

fn on_screen(c: vec3<f32>) -> vec3<f32> {
    return pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
}

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) room: f32,
}

@vertex
fn surface_corner(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) room: f32,
) -> Surface {
    var out: Surface;
    out.world = risen(position);
    out.clip = frame.camera * vec4<f32>(out.world, 1.0);
    out.normal = normal;
    out.color = color;
    out.room = room;
    return out;
}

// How much sun reaches a point: 1 in the open, 0 in shadow.
fn sunlight(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    // Start a little off the surface, or it would shade itself.
    let p = frame.sun_camera * vec4<f32>(world + normal * 0.04, 1.0);
    let uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    var sum = 0.0;
    for (var x = -1; x <= 1; x = x + 1) {
        for (var y = -1; y <= 1; y = y + 1) {
            let near = uv + vec2<f32>(f32(x), f32(y)) / SHADOW_SIZE;
            sum = sum + textureSampleCompareLevel(shadow_map, shadow_edge, near, p.z - 0.0006);
        }
    }
    let outside = uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || p.z > 1.0;
    return select(sum / 9.0, 1.0, outside);
}

@fragment
fn surface_color(in: Surface) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);
    var base = in.color.rgb;
    if (in.room >= 0.0) {
        if (abs(in.room - frame.marked.x) < 0.5) {
            base = mix(base, frame.accent.rgb, 0.6);
        } else if (abs(in.room - frame.marked.y) < 0.5) {
            base = mix(base, vec3<f32>(1.0), 0.35);
        }
    }

    let facing = max(dot(normal, frame.sun.xyz), 0.0);
    let sun = facing * sunlight(in.world, normal);
    // Walls get less light from the sky near the floor. It makes them stand on it.
    let corner = mix(0.72, 1.0, smoothstep(0.0, 1.1, in.world.y));
    let open = select(corner, 1.0, abs(normal.y) > 0.5);
    let sky = mix(vec3<f32>(0.22, 0.21, 0.20), vec3<f32>(0.42, 0.46, 0.52), 0.5 + 0.5 * normal.y) * open;
    let light = sky + vec3<f32>(0.98, 0.91, 0.80) * 0.72 * sun;
    return vec4<f32>(on_screen(base * light), in.color.a);
}

// The house as the sun sees it. Only the depth is kept.
@vertex
fn shadow_corner(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return frame.sun_camera * vec4<f32>(risen(position), 1.0);
}

@vertex
fn line_end(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    // A touch closer to the eye, so a line wins from the surface it lies on.
    let p = frame.eye.xyz + (risen(position) - frame.eye.xyz) * 0.9985;
    return frame.camera * vec4<f32>(p, 1.0);
}

@fragment
fn line_color() -> @location(0) vec4<f32> {
    return vec4<f32>(0.09, 0.10, 0.12, 0.55);
}

struct Sky {
    @builtin(position) clip: vec4<f32>,
    @location(0) height: f32,
}

// One triangle that covers the whole picture.
@vertex
fn sky_corner(@builtin(vertex_index) i: u32) -> Sky {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Sky;
    out.clip = vec4<f32>(p * 2.0 - 1.0, 1.0, 1.0);
    out.height = p.y;
    return out;
}

@fragment
fn sky_color(in: Sky) -> @location(0) vec4<f32> {
    let low = vec3<f32>(0.075, 0.082, 0.095);
    let high = vec3<f32>(0.165, 0.182, 0.208);
    return vec4<f32>(mix(low, high, clamp(in.height, 0.0, 1.0)), 1.0);
}
