//! The orbit camera: yaw and pitch around the tree's axis, zoom, easing to the four views,
//! auto-rotate, and rays for pointer events. Pure Rust, without web types.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{Mat4, Vec3, Vec4};

/// Preset horizontal viewing angles around the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraView {
    Front,
    Right,
    Back,
    Left,
}

impl CameraView {
    /// The yaw of the camera: the front view looks from `+z` (world units, which is `-z` in
    /// the points file), the right one from `+x`.
    pub fn yaw(self) -> f32 {
        match self {
            CameraView::Front => 0.0,
            CameraView::Right => FRAC_PI_2,
            CameraView::Back => PI,
            CameraView::Left => -FRAC_PI_2,
        }
    }
}

/// Where the tree sits in the canvas, in fractions of its size: the centre of the tree at
/// (`cx`, `cy`) from the top left, and its height `h` (at zoom 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Focus {
    pub cx: f32,
    pub cy: f32,
    pub h: f32,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            cx: 0.5,
            cy: 0.49,
            h: 0.6,
        }
    }
}

const FOV_Y: f32 = 30.0 * PI / 180.0;
pub const PITCH_MIN: f32 = -8.0 * PI / 180.0;
pub const PITCH_MAX: f32 = 35.0 * PI / 180.0;
pub const ZOOM_MIN: f32 = 0.6;
pub const ZOOM_MAX: f32 = 2.2;
const DEFAULT_PITCH: f32 = 0.12;
/// The part of the canvas's width the tree may take at zoom 1.
const FIT_WIDTH: f32 = 0.72;
const VIEW_PITCH: f32 = 0.08;
/// Radians per second.
const AUTO_ROTATE: f32 = 0.12;
/// Radians per CSS pixel dragged.
const ORBIT_YAW: f32 = 0.008;
const ORBIT_PITCH: f32 = 0.004;

#[derive(Debug, Clone)]
pub struct Camera {
    /// The point on the axis the camera looks at (world units).
    target: Vec3,
    tree_height: f32,
    tree_width: f32,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    /// Easing towards these, after a view button or a reset.
    goal_yaw: Option<f32>,
    goal_pitch: Option<f32>,
    pub auto_rotate: bool,
    /// No easing and no auto-rotate.
    pub reduced_motion: bool,
    focus: Focus,
    /// Width over height of the canvas.
    aspect: f32,
}

impl Camera {
    pub fn new(target: Vec3, tree_height: f32) -> Self {
        Self {
            target,
            tree_height,
            tree_width: tree_height * 0.7,
            yaw: 0.0,
            pitch: DEFAULT_PITCH,
            zoom: 1.0,
            goal_yaw: None,
            goal_pitch: None,
            auto_rotate: true,
            reduced_motion: false,
            focus: Focus::default(),
            aspect: 1.0,
        }
    }

    pub fn set_tree(&mut self, target: Vec3, tree_height: f32, tree_width: f32) {
        self.target = target;
        self.tree_height = tree_height;
        self.tree_width = tree_width;
    }

    pub fn set_aspect(&mut self, aspect: f32) {
        self.aspect = aspect.max(0.01);
    }

    pub fn set_focus(&mut self, focus: Focus) {
        self.focus = focus;
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    #[cfg(test)]
    pub fn zoom_factor(&self) -> f32 {
        self.zoom
    }

    #[cfg(test)]
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    #[cfg(test)]
    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    /// Moves the camera for `dt` seconds; whether it moved.
    pub fn update(&mut self, dt: f32) -> bool {
        let rate = (dt * 6.0).min(1.0);
        let mut moved = false;
        if let Some(goal) = self.goal_yaw {
            let d = goal - self.yaw;
            if d.abs() < 0.002 || self.reduced_motion {
                self.yaw = goal;
                self.goal_yaw = None;
            } else {
                self.yaw += d * rate;
            }
            moved = true;
        } else if self.auto_rotate && !self.reduced_motion {
            self.yaw = (self.yaw + dt * AUTO_ROTATE) % TAU;
            moved = true;
        }
        if let Some(goal) = self.goal_pitch {
            let d = goal - self.pitch;
            if d.abs() < 0.001 || self.reduced_motion {
                self.pitch = goal;
                self.goal_pitch = None;
            } else {
                self.pitch += d * rate;
            }
            moved = true;
        }
        moved
    }

    #[cfg(test)]
    /// Whether the camera will move by itself.
    pub fn is_moving(&self) -> bool {
        self.goal_yaw.is_some()
            || self.goal_pitch.is_some()
            || (self.auto_rotate && !self.reduced_motion)
    }

    /// Eases to a view, the shortest way round.
    pub fn set_view(&mut self, view: CameraView) {
        let current = self.yaw.rem_euclid(TAU);
        self.yaw = current;
        let d = (view.yaw() - current + PI).rem_euclid(TAU) - PI;
        self.goal_yaw = Some(current + d);
        self.goal_pitch = Some(VIEW_PITCH);
        self.auto_rotate = false;
        if self.reduced_motion {
            self.update(0.0);
        }
    }

    /// Turns the camera after a drag of `dx`, `dy` CSS pixels.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.goal_yaw = None;
        self.goal_pitch = None;
        self.yaw = (self.yaw - dx * ORBIT_YAW).rem_euclid(TAU);
        self.pitch = (self.pitch + dy * ORBIT_PITCH).clamp(PITCH_MIN, PITCH_MAX);
    }

    /// Zooms in (`factor` > 1) or out.
    pub fn zoom(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
    }

    pub fn reset(&mut self) {
        self.zoom = 1.0;
        self.goal_yaw = Some(if self.yaw > PI { TAU } else { 0.0 });
        self.goal_pitch = Some(DEFAULT_PITCH);
        if self.reduced_motion {
            self.update(0.0);
        }
    }

    /// Far enough for the tree to fill the focus's height, and to fit in the canvas's width.
    pub fn distance(&self) -> f32 {
        let tan = (FOV_Y / 2.0).tan();
        let for_height = self.tree_height / (2.0 * self.focus.h * tan);
        let for_width = self.tree_width / (2.0 * FIT_WIDTH * self.aspect * tan);
        for_height.max(for_width) / self.zoom
    }

    pub fn position(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance()
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.position(), self.target, Vec3::Y)
    }

    pub fn projection(&self) -> Mat4 {
        let d = self.distance();
        let near = (d - self.tree_height * 1.5).max(d * 0.05);
        let far = d + self.tree_height * 3.0;
        let lens = Mat4::perspective_rh_gl(FOV_Y, self.aspect, near, far);
        // Shift the image so that the target lands on the focus point.
        let shift = Vec3::new(2.0 * self.focus.cx - 1.0, 1.0 - 2.0 * self.focus.cy, 0.0);
        Mat4::from_translation(shift) * lens
    }

    pub fn view_projection(&self) -> Mat4 {
        self.projection() * self.view()
    }

    /// Pixels per world unit at a clip-space `w` of 1, for a canvas `height` pixels high.
    pub fn pixels_per_unit(&self, height: f32) -> f32 {
        height * 0.5 / (FOV_Y / 2.0).tan()
    }

    /// Where a world point lands, in fractions of the canvas from the top left.
    pub fn project(&self, p: Vec3) -> (f32, f32) {
        let c = self.view_projection() * p.extend(1.0);
        let ndc = c.truncate() / c.w;
        ((ndc.x + 1.0) * 0.5, (1.0 - ndc.y) * 0.5)
    }

    /// The ray under a point of the canvas, in fractions from the top left: origin and
    /// direction in world units.
    pub fn ray(&self, x: f32, y: f32) -> (Vec3, Vec3) {
        let inverse = self.view_projection().inverse();
        let ndc = (2.0 * x - 1.0, 1.0 - 2.0 * y);
        let unproject = |z: f32| {
            let p = inverse * Vec4::new(ndc.0, ndc.1, z, 1.0);
            p.truncate() / p.w
        };
        let near = unproject(-1.0);
        let far = unproject(1.0);
        (near, (far - near).normalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: Vec3, expected: Vec3) {
        assert!(
            (actual - expected).length() < 1e-4,
            "expected {expected:?}, got {actual:?}"
        );
    }

    fn settled(mut camera: Camera) -> Camera {
        for _ in 0..600 {
            camera.update(1.0 / 60.0);
        }
        camera
    }

    #[test]
    fn camera_views_position_and_orient_around_tree() {
        let mut camera = Camera::new(Vec3::ZERO, 2.0);
        camera.auto_rotate = false;
        for (view, side) in [
            (CameraView::Front, Vec3::Z),
            (CameraView::Right, Vec3::X),
            (CameraView::Back, Vec3::NEG_Z),
            (CameraView::Left, Vec3::NEG_X),
        ] {
            camera.set_view(view);
            camera = settled(camera);
            let position = camera.position();
            let horizontal = Vec3::new(position.x, 0.0, position.z).normalize();
            assert_close(horizontal, side);
            assert!((camera.pitch() - VIEW_PITCH).abs() < 1e-3);
            // The tree's axis is in the middle of the picture, and up is up.
            let (x, _) = camera.project(Vec3::ZERO);
            assert!((x - 0.5).abs() < 1e-4, "{view:?}: {x}");
            let (_, top) = camera.project(Vec3::Y * 0.5);
            let (_, bottom) = camera.project(Vec3::Y * -0.5);
            assert!(top < bottom);
        }
    }

    #[test]
    fn views_ease_the_shortest_way_round() {
        let mut camera = Camera::new(Vec3::ZERO, 2.0);
        camera.auto_rotate = false;
        camera.orbit(-(5.5 / ORBIT_YAW), 0.0); // yaw 5.5, just short of a full turn
        camera.set_view(CameraView::Front);
        let before = camera.yaw();
        camera.update(1.0 / 60.0);
        assert!(camera.yaw() > before, "turned the long way");
        camera = settled(camera);
        assert!(camera.yaw().rem_euclid(TAU) < 1e-3 || camera.yaw().rem_euclid(TAU) > TAU - 1e-3);
        assert!(!camera.is_moving());
    }

    #[test]
    fn a_view_stops_auto_rotate_and_reduced_motion_jumps() {
        let mut camera = Camera::new(Vec3::ZERO, 2.0);
        assert!(camera.is_moving());
        camera.reduced_motion = true;
        assert!(!camera.is_moving());
        camera.set_view(CameraView::Back);
        assert!((camera.yaw().rem_euclid(TAU) - PI).abs() < 1e-4);
        assert!(!camera.auto_rotate);
        assert!(!camera.update(0.1));
    }

    #[test]
    fn pitch_and_zoom_are_limited() {
        let mut camera = Camera::new(Vec3::ZERO, 2.0);
        camera.orbit(0.0, 10_000.0);
        assert_eq!(camera.pitch(), PITCH_MAX);
        camera.orbit(0.0, -10_000.0);
        assert_eq!(camera.pitch(), PITCH_MIN);
        camera.zoom(100.0);
        assert_eq!(camera.zoom_factor(), ZOOM_MAX);
        camera.zoom(0.0001);
        assert_eq!(camera.zoom_factor(), ZOOM_MIN);
    }

    #[test]
    fn the_tree_fills_the_focus() {
        let mut camera = Camera::new(Vec3::new(0.0, 1.0, 0.0), 2.0);
        camera.auto_rotate = false;
        camera.set_view(CameraView::Front);
        camera = settled(camera);
        camera.set_aspect(0.5);
        camera.set_focus(Focus {
            cx: 0.5,
            cy: 0.21,
            h: 0.22,
        });
        let (x, y) = camera.project(Vec3::new(0.0, 1.0, 0.0));
        assert!(
            (x - 0.5).abs() < 1e-4 && (y - 0.21).abs() < 1e-4,
            "{x}, {y}"
        );
        let (_, top) = camera.project(Vec3::new(0.0, 2.0, 0.0));
        let (_, bottom) = camera.project(Vec3::new(0.0, 0.0, 0.0));
        assert!((bottom - top - 0.22).abs() < 0.03, "{}", bottom - top);
    }

    #[test]
    fn rays_go_through_the_points_they_come_from() {
        let mut camera = Camera::new(Vec3::new(0.1, 0.2, -0.1), 2.0);
        camera.orbit(80.0, 30.0);
        camera.set_aspect(1.6);
        // The centre of the focus looks at the target.
        let focus = camera.focus();
        let (origin, direction) = camera.ray(focus.cx, focus.cy);
        let to_target = (Vec3::new(0.1, 0.2, -0.1) - origin).normalize();
        assert_close(direction, to_target);
        // A corner's ray passes through what the corner shows.
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (origin, direction) = camera.ray(x, y);
            let p = origin + direction * camera.distance();
            let (px, py) = camera.project(p);
            assert!(
                (px - x).abs() < 1e-3 && (py - y).abs() < 1e-3,
                "{x},{y}: {px},{py}"
            );
            assert!((direction.length() - 1.0).abs() < 1e-5);
        }
    }
}

#[cfg(test)]
mod width_tests {
    use super::*;

    #[test]
    fn a_narrow_canvas_moves_the_camera_back() {
        let mut camera = Camera::new(Vec3::ZERO, 2.0);
        camera.set_aspect(1.6);
        let wide = camera.distance();
        camera.set_aspect(0.46);
        assert!(camera.distance() > wide);
    }
}
