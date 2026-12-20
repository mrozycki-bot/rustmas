use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::{Mutex, mpsc};

use bevy::core_pipeline::bloom::BloomSettings;
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::camera::Projection;

/// Preset horizontal viewing angles around the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraView {
    Front,
    Right,
    Back,
    Left,
}

impl CameraView {
    pub(crate) fn rotation(self) -> Quat {
        match self {
            CameraView::Front => Quat::IDENTITY,
            CameraView::Right => Quat::from_rotation_y(FRAC_PI_2),
            CameraView::Back => Quat::from_rotation_y(PI),
            CameraView::Left => Quat::from_rotation_y(-FRAC_PI_2),
        }
    }
}

/// Handle for sending camera view commands to a running visualizer.
#[derive(Clone)]
pub struct CameraControl {
    sender: mpsc::Sender<CameraView>,
}

impl CameraControl {
    pub fn channel() -> (Self, CameraCommandReceiver) {
        let (sender, receiver) = mpsc::channel();
        (Self { sender }, CameraCommandReceiver(Mutex::new(receiver)))
    }

    pub fn set_view(&self, view: CameraView) {
        let _ = self.sender.send(view);
    }
}

/// Receiver resource consumed by the camera system to apply external view commands.
#[derive(Resource)]
pub struct CameraCommandReceiver(Mutex<mpsc::Receiver<CameraView>>);

// From: https://bevy-cheatbook.github.io/cookbook/pan-orbit-camera.html
// See https://github.com/bevy-cheatbook/bevy-cheatbook/blob/a19c0c371c453d8ac2e186849a4cbfd6920c0d1d/src/code/examples/pan-orbit-camera.rs

/// Tags an entity as capable of panning and orbiting.
#[derive(Component)]
pub struct PanOrbitCamera {
    /// The "focus point" to orbit around. It is automatically updated when panning the camera
    pub focus: Vec3,
    pub radius: f32,
    pub upside_down: bool,
}

impl Default for PanOrbitCamera {
    fn default() -> Self {
        PanOrbitCamera {
            focus: Vec3::ZERO,
            radius: 5.0,
            upside_down: false,
        }
    }
}

/// Pan the camera with middle mouse click, zoom with scroll wheel, orbit with right mouse click,
/// or snap to preset views with F (front), R (right), B (back), L (left) or via `CameraControl`.
pub fn pan_orbit_camera(
    // windows: Res<Windows>,
    mut ev_motion: EventReader<MouseMotion>,
    mut ev_scroll: EventReader<MouseWheel>,
    input_mouse: Res<ButtonInput<MouseButton>>,
    input_keyboard: Res<ButtonInput<KeyCode>>,
    camera_commands: Option<Res<CameraCommandReceiver>>,
    mut query: Query<(
        &mut PanOrbitCamera,
        &mut FogSettings,
        &mut Transform,
        &Projection,
    )>,
) {
    // change input mapping for orbit and panning here
    let orbit_button = MouseButton::Right;
    let pan_button = MouseButton::Middle;

    let mut pan = Vec2::ZERO;
    let mut rotation_move = Vec2::ZERO;
    let mut scroll = 0.0;
    let mut orbit_button_changed = false;
    let mut requested_view = None;

    if let Some(commands) = camera_commands
        && let Ok(rx) = commands.0.lock()
    {
        while let Ok(view) = rx.try_recv() {
            requested_view = Some(view);
        }
    }

    let modifier_pressed = input_keyboard.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::AltLeft,
        KeyCode::AltRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    if !modifier_pressed {
        if input_keyboard.just_pressed(KeyCode::KeyF) {
            requested_view = Some(CameraView::Front);
        } else if input_keyboard.just_pressed(KeyCode::KeyR) {
            requested_view = Some(CameraView::Right);
        } else if input_keyboard.just_pressed(KeyCode::KeyB) {
            requested_view = Some(CameraView::Back);
        } else if input_keyboard.just_pressed(KeyCode::KeyL) {
            requested_view = Some(CameraView::Left);
        }
    }

    if input_mouse.pressed(orbit_button) {
        rotation_move += ev_motion.read().map(|ev| ev.delta).sum::<Vec2>();
    } else if input_mouse.pressed(pan_button) {
        // Pan only if we're not rotating at the moment
        pan += ev_motion.read().map(|ev| ev.delta).sum::<Vec2>();
    }
    scroll += ev_scroll.read().map(|ev| ev.y.signum() * 0.3).sum::<f32>();
    if input_mouse.just_released(orbit_button) || input_mouse.just_pressed(orbit_button) {
        orbit_button_changed = true;
    }

    for (mut pan_orbit, mut fog, mut transform, projection) in query.iter_mut() {
        if orbit_button_changed {
            // only check for upside down when orbiting started or ended this frame
            // if the camera is "upside" down, panning horizontally would be inverted, so invert the input to make it correct
            let up = transform.rotation * Vec3::Y;
            pan_orbit.upside_down = up.y <= 0.0;
        }

        let mut any = false;
        if let Some(view) = requested_view {
            any = true;
            transform.rotation = view.rotation();
            pan_orbit.upside_down = false;
        } else if rotation_move.length_squared() > 0.0 {
            any = true;
            // let window = get_primary_window_size(&windows);
            let delta_x = {
                let delta = rotation_move.x / 800.0 * std::f32::consts::PI * 2.0;
                if pan_orbit.upside_down { -delta } else { delta }
            };
            let delta_y = rotation_move.y / 600.0 * std::f32::consts::PI;
            let yaw = Quat::from_rotation_y(-delta_x);
            let pitch = Quat::from_rotation_x(-delta_y);
            transform.rotation = yaw * transform.rotation; // rotate around global y axis
            transform.rotation *= pitch; // rotate around local x axis
        } else if pan.length_squared() > 0.0 {
            any = true;
            // make panning distance independent of resolution and FOV,
            // let window = get_primary_window_size(&windows);
            if let Projection::Perspective(projection) = projection {
                pan *= Vec2::new(projection.fov * projection.aspect_ratio, projection.fov)
                    / Vec2::new(800.0, 600.0);
            }
            // translate by local axes
            let right = transform.rotation * Vec3::X * -pan.x;
            let up = transform.rotation * Vec3::Y * pan.y;
            // make panning proportional to distance away from focus point
            let translation = (right + up) * pan_orbit.radius;
            pan_orbit.focus += translation;
        } else if scroll.abs() > 0.0 {
            any = true;
            pan_orbit.radius -= scroll * pan_orbit.radius * 0.2;
            // dont allow zoom to reach zero or you get stuck
            pan_orbit.radius = f32::max(pan_orbit.radius, 0.05);
        }

        if any {
            // emulating parent/child to make the yaw/y-axis rotation behave like a turntable
            // parent = x and y rotation
            // child = z-offset
            let rot_matrix = Mat3::from_quat(transform.rotation);
            transform.translation =
                pan_orbit.focus + rot_matrix.mul_vec3(Vec3::new(0.0, 0.0, pan_orbit.radius));
            fog.falloff = FogFalloff::Linear {
                start: transform.translation.length() - 1.0,
                end: transform.translation.length() + 0.5,
            };
        }
    }

    // consume any remaining events, so they don't pile up if we don't need them
    // (and also to avoid Bevy warning us about not checking events every frame update)
    ev_motion.clear();
}

/// Spawn a camera like this
pub fn spawn_camera(mut commands: Commands) {
    // Lights fit within a bounding box from -1.0 to 1.0 in all 3 axes.
    // This places the camera in front of the tree.
    let translation = Vec3::new(0.0, 0.0, 3.0);
    let radius = translation.length();

    commands.spawn((
        Camera3dBundle {
            transform: Transform::from_translation(translation).looking_at(Vec3::ZERO, Vec3::Y),
            camera: Camera {
                hdr: true,
                ..default()
            },
            ..default()
        },
        BloomSettings {
            intensity: 0.3,
            ..default()
        },
        FogSettings {
            color: Color::BLACK,
            falloff: FogFalloff::Linear {
                start: 2.0,
                end: 3.5,
            },
            ..default()
        },
        PanOrbitCamera {
            radius,
            ..default()
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_vec3_approx(actual: Vec3, expected: Vec3) {
        assert!(
            (actual - expected).length() < 1e-5,
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn camera_views_position_and_orient_around_tree() {
        let radius = 3.0;
        let cases = [
            (
                CameraView::Front,
                Vec3::new(0.0, 0.0, radius),
                Vec3::NEG_Z,
                Vec3::X,
            ),
            (
                CameraView::Right,
                Vec3::new(radius, 0.0, 0.0),
                Vec3::NEG_X,
                Vec3::NEG_Z,
            ),
            (
                CameraView::Back,
                Vec3::new(0.0, 0.0, -radius),
                Vec3::Z,
                Vec3::NEG_X,
            ),
            (
                CameraView::Left,
                Vec3::new(-radius, 0.0, 0.0),
                Vec3::X,
                Vec3::Z,
            ),
        ];

        for (view, expected_pos, expected_forward, expected_right) in cases {
            let rot = view.rotation();
            let pos = Mat3::from_quat(rot).mul_vec3(Vec3::new(0.0, 0.0, radius));
            assert_vec3_approx(pos, expected_pos);
            assert_vec3_approx(rot * Vec3::NEG_Z, expected_forward);
            assert_vec3_approx(rot * Vec3::X, expected_right);
            assert_vec3_approx(rot * Vec3::Y, Vec3::Y);
        }
    }
}
