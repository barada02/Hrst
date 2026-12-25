//! A camera that circles around a point on the ground, and the maths it needs.
//!
//! Space is as in glTF: metres, y up, x east, north towards -z.

use hrst_doc::Side;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub type V3 = [f32; 3];
/// Columns, as shaders expect them.
pub type M4 = [[f32; 4]; 4];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, k: f32) -> V3 {
    a.map(|v| v * k)
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn unit(a: V3) -> V3 {
    scale(a, 1.0 / dot(a, a).sqrt().max(1e-9))
}
fn mul(a: &M4, b: &M4) -> M4 {
    b.map(|col| [0, 1, 2, 3].map(|row| (0..4).map(|k| a[k][row] * col[k]).sum()))
}

/// Height of the picture, as an angle.
const FOV: f32 = 0.70;
/// Never quite straight down, where "up" on the screen would be undefined.
const STEEPEST: f32 = FRAC_PI_2 - 0.004;
const FLATTEST: f32 = 0.06;

/// Right, up and back (towards the viewer), for looking along `-back`.
fn axes(back: V3) -> [V3; 3] {
    let right = unit(cross([0.0, 1.0, 0.0], back));
    [right, cross(back, right), back]
}

/// Moves the world so that `eye` is the origin and the axes are x, y and z.
fn view(eye: V3, [r, u, b]: [V3; 3]) -> M4 {
    [
        [r[0], u[0], b[0], 0.0],
        [r[1], u[1], b[1], 0.0],
        [r[2], u[2], b[2], 0.0],
        [-dot(r, eye), -dot(u, eye), -dot(b, eye), 1.0],
    ]
}

/// The world as the sun sees it, covering everything within `radius` of the
/// middle. Depth runs from 0 to 1.
pub fn sun_view(to_sun: V3, radius: f32) -> M4 {
    let far = 4.0 * radius;
    let flat = [
        [1.0 / radius, 0.0, 0.0, 0.0],
        [0.0, 1.0 / radius, 0.0, 0.0],
        [0.0, 0.0, -1.0 / far, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mul(&flat, &view(scale(to_sun, 2.0 * radius), axes(to_sun)))
}

/// Where the camera is: on a ball around `target`, which lies on the ground.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub target: V3,
    /// 0 looks from the south, a quarter turn looks from the east.
    pub yaw: f32,
    /// 0 is level with the ground, a quarter turn looks straight down.
    pub pitch: f32,
    pub distance: f32,
}

impl Pose {
    /// Looks at the whole plot from the street, a little from one corner.
    pub fn from_street(street: Side, plot: [f32; 2], aspect: f32) -> Pose {
        let side = match street {
            Side::South => 0.0,
            Side::East => FRAC_PI_2,
            Side::North => PI,
            Side::West => 3.0 * FRAC_PI_2,
        };
        Pose { target: [0.0; 3], yaw: side + 0.45, pitch: 0.90, distance: Pose::to_fit(plot, aspect) }
    }

    /// Straight down, north up, like the floor plan.
    pub fn from_above(plot: [f32; 2], aspect: f32) -> Pose {
        Pose { target: [0.0; 3], yaw: 0.0, pitch: STEEPEST, distance: Pose::to_fit(plot, aspect) }
    }

    fn to_fit([w, d]: [f32; 2], aspect: f32) -> f32 {
        let half = (FOV / 2.0).min(((FOV / 2.0).tan() * aspect).atan());
        w.hypot(d) / 2.0 / half.sin() * 1.06
    }

    fn back(&self) -> V3 {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        [sy * cp, sp, cy * cp]
    }

    pub fn eye(&self) -> V3 {
        add(self.target, scale(self.back(), self.distance))
    }

    /// World to clip space, with depth from 0 to 1.
    pub fn matrix(&self, aspect: f32) -> M4 {
        let (near, far) = (self.distance * 0.02 + 0.05, self.distance * 4.0 + 300.0);
        let f = 1.0 / (FOV / 2.0).tan();
        let lens = [
            [f / aspect, 0.0, 0.0, 0.0],
            [0.0, f, 0.0, 0.0],
            [0.0, 0.0, far / (near - far), -1.0],
            [0.0, 0.0, near * far / (near - far), 0.0],
        ];
        mul(&lens, &view(self.eye(), axes(self.back())))
    }

    /// Where a point appears, with (-1, -1) bottom left and (1, 1) top right.
    pub fn project(&self, p: V3, aspect: f32) -> Option<[f32; 2]> {
        let m = self.matrix(aspect);
        let row = |i: usize| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2] + m[3][i];
        let w = row(3);
        (w > 0.01).then(|| [row(0) / w, row(1) / w])
    }

    /// The direction of sight through a point of the picture.
    pub fn ray(&self, [x, y]: [f32; 2], aspect: f32) -> V3 {
        let [right, up, back] = axes(self.back());
        let half = (FOV / 2.0).tan();
        unit(add(add(scale(right, x * half * aspect), scale(up, y * half)), scale(back, -1.0)))
    }

    /// The spot on the ground seen at a point of the picture.
    pub fn ground(&self, at: [f32; 2], aspect: f32) -> Option<V3> {
        let (eye, ray) = (self.eye(), self.ray(at, aspect));
        let steps = -eye[1] / ray[1];
        (ray[1] < -1e-3 && steps < self.distance * 8.0).then(|| add(eye, scale(ray, steps)))
    }

    pub fn turn(&mut self, right: f32, down: f32) {
        self.yaw -= right;
        self.pitch = (self.pitch + down).clamp(FLATTEST, STEEPEST);
    }

    /// Slides over the ground so that what was at `from` comes to `to`.
    pub fn slide(&mut self, from: [f32; 2], to: [f32; 2], aspect: f32) {
        if let (Some(a), Some(b)) = (self.ground(from, aspect), self.ground(to, aspect)) {
            let step = sub(a, b);
            let size = dot(step, step).sqrt();
            // Near the horizon a small move of the hand is a huge step.
            let limit = (self.distance * 0.5 / size.max(1e-6)).min(1.0);
            self.target = add(self.target, scale(step, limit));
            self.target[1] = 0.0;
        }
    }

    /// Changes the distance by a factor, keeping the spot at `at` in place.
    pub fn zoom(&mut self, factor: f32, at: [f32; 2], aspect: f32) {
        let distance = (self.distance * factor).clamp(2.0, 600.0);
        let factor = distance / self.distance;
        if let Some(spot) = self.ground(at, aspect) {
            // Shrinking everything towards that spot leaves it where it is.
            self.target = add(spot, scale(sub(self.target, spot), factor));
            self.target[1] = 0.0;
        }
        self.distance = distance;
    }
}

/// A pose that glides to where it should be.
pub struct Camera {
    pub now: Pose,
    pub goal: Pose,
}

impl Camera {
    pub fn at(pose: Pose) -> Camera {
        Camera { now: pose, goal: pose }
    }

    /// Glides to a pose, turning the short way round.
    pub fn go(&mut self, mut pose: Pose) {
        pose.yaw = self.now.yaw + (pose.yaw - self.now.yaw + PI).rem_euclid(TAU) - PI;
        self.goal = pose;
    }

    /// Follows the hand directly.
    pub fn hold(&mut self, change: impl FnOnce(&mut Pose)) {
        change(&mut self.now);
        self.goal = self.now;
    }

    /// Moves on by `seconds`. Returns true while there is still some way to go.
    pub fn step(&mut self, seconds: f32) -> bool {
        let k = 1.0 - (-14.0 * seconds.clamp(0.0, 0.1)).exp();
        let (a, b) = (self.now, self.goal);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        self.now = Pose {
            target: [0, 1, 2].map(|i| mix(a.target[i], b.target[i])),
            yaw: mix(a.yaw, b.yaw),
            pitch: mix(a.pitch, b.pitch),
            distance: mix(a.distance, b.distance),
        };
        let left = sub(self.now.target, b.target);
        let near = dot(left, left).sqrt() + (self.now.distance - b.distance).abs() < 1e-3 * b.distance
            && (self.now.yaw - b.yaw).abs() + (self.now.pitch - b.pitch).abs() < 1e-3;
        if near {
            self.now = b;
        }
        !near
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    fn pose() -> Pose {
        Pose { target: [1.0, 0.0, -2.0], yaw: 0.6, pitch: 0.8, distance: 20.0 }
    }

    #[test]
    fn the_target_is_in_the_middle_and_the_compass_is_right() {
        let from_south = Pose { yaw: 0.0, ..pose() };
        let [x, y, z] = from_south.target;
        assert!(close(from_south.project([x, y, z], 1.5).unwrap(), [0.0, 0.0]));
        let east = from_south.project([x + 1.0, y, z], 1.5).unwrap();
        let north = from_south.project([x, y, z - 1.0], 1.5).unwrap();
        assert!(east[0] > 0.01 && north[1] > 0.01, "{east:?} {north:?}");
        // From the east, north is on the right.
        let from_east = Pose { yaw: FRAC_PI_2, ..pose() };
        assert!(from_east.project([x, y, z - 1.0], 1.5).unwrap()[0] > 0.01);
        // From above it is a map.
        let above = Pose::from_above([10.0, 10.0], 1.0);
        assert!(above.project([0.0, 0.0, -3.0], 1.0).unwrap()[1] > 0.1);
    }

    #[test]
    fn sight_and_picture_agree() {
        for at in [[0.0, 0.0], [0.7, -0.4], [-0.9, 0.3]] {
            let spot = pose().ground(at, 1.6).unwrap();
            assert!(spot[1].abs() < 1e-3 && close(pose().project(spot, 1.6).unwrap(), at));
        }
    }

    #[test]
    fn zoom_and_slide_keep_the_spot_under_the_hand() {
        let mut p = pose();
        let spot = p.ground([0.5, -0.2], 1.6).unwrap();
        p.zoom(0.6, [0.5, -0.2], 1.6);
        assert!(p.distance < 13.0 && close(p.project(spot, 1.6).unwrap(), [0.5, -0.2]));
        p.slide([0.5, -0.2], [0.1, -0.3], 1.6);
        assert!(close(p.project(spot, 1.6).unwrap(), [0.1, -0.3]));
    }

    #[test]
    fn the_whole_plot_fits() {
        for (plot, aspect) in [([12.0, 10.0], 1.7), ([8.0, 30.0], 1.7), ([20.0, 8.0], 0.6)] {
            for street in Side::ALL {
                let p = Pose::from_street(street, plot, aspect);
                for (x, z) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                    let [a, b] = p.project([x * plot[0], 0.0, z * plot[1]], aspect).unwrap();
                    assert!(a.abs() < 1.0 && b.abs() < 1.0, "{street:?} {plot:?}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn glides_the_short_way_and_arrives() {
        let mut c = Camera::at(Pose { yaw: 0.1, ..pose() });
        c.go(Pose { yaw: TAU - 0.1, ..pose() });
        assert!((c.goal.yaw + 0.1).abs() < 1e-4);
        assert!((0..200).any(|_| !c.step(0.016)));
        assert_eq!(c.now, c.goal);
    }

    #[test]
    fn the_sun_sees_everything_near_the_middle() {
        let m = sun_view(unit([0.5, 0.8, 0.4]), 10.0);
        for p in [[9.0, 0.0, 0.0], [0.0, 3.0, -9.0], [-6.0, 0.0, 6.0]] {
            let v = [0, 1, 2].map(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2] + m[3][i]);
            assert!(v[0].abs() <= 1.0 && v[1].abs() <= 1.0 && (0.0..=1.0).contains(&v[2]), "{v:?}");
        }
    }
}
