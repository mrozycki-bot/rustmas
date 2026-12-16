//! Pure arithmetic of the screens: the size of uploaded pictures, panning and zooming the
//! reference picture, and which light a tap hits.

use webapi_model::capture::CaptureLightDetection;

/// The size a picture of `width` x `height` is scaled to so that its long side is at most `max`.
/// Smaller pictures are not enlarged.
pub fn fit_within(width: u32, height: u32, max: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= max || long == 0 {
        return (width, height);
    }
    let scale = |side: u32| {
        let scaled = (u64::from(side) * u64::from(max) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(scaled.max(1)).expect("it is at most max")
    };
    (scale(width), scale(height))
}

/// How a picture is placed on the screen: `screen = picture * scale + offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

/// How far the picture can be zoomed in, relative to showing it whole.
const MAX_ZOOM: f64 = 12.0;

impl Viewport {
    /// The picture as large as the area allows, centred.
    pub fn fit(area: (f64, f64), picture: (f64, f64)) -> Self {
        let scale = (area.0 / picture.0).min(area.1 / picture.1);
        Self {
            scale,
            x: (area.0 - picture.0 * scale) / 2.0,
            y: (area.1 - picture.1 * scale) / 2.0,
        }
    }

    pub fn to_picture(self, screen: (f64, f64)) -> (f64, f64) {
        (
            (screen.0 - self.x) / self.scale,
            (screen.1 - self.y) / self.scale,
        )
    }

    pub fn to_screen(self, picture: (f64, f64)) -> (f64, f64) {
        (
            picture.0 * self.scale + self.x,
            picture.1 * self.scale + self.y,
        )
    }

    pub fn pan(self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    /// Zooms by `factor`, keeping what is under `around` (a screen point) where it is. The zoom
    /// stays between the whole picture (`whole`, the viewport of [`Viewport::fit`]) and
    /// [`MAX_ZOOM`] times that.
    pub fn zoom(self, factor: f64, around: (f64, f64), whole: Viewport) -> Self {
        let scale = (self.scale * factor).clamp(whole.scale, whole.scale * MAX_ZOOM);
        let ratio = scale / self.scale;
        Self {
            scale,
            x: around.0 - (around.0 - self.x) * ratio,
            y: around.1 - (around.1 - self.y) * ratio,
        }
    }
}

/// What a light looks like on the reference picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Found,
    NotFound,
    Rejected,
}

/// `None` for a skipped light: there is nothing to see.
pub fn mark_of(light: &CaptureLightDetection) -> Option<Mark> {
    if light.skipped {
        None
    } else if light.rejected {
        Some(Mark::Rejected)
    } else if light.detected {
        Some(Mark::Found)
    } else {
        Some(Mark::NotFound)
    }
}

/// What a tap on a light asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Reject(usize),
    Restore(usize),
}

/// A tap on a marked light rejects it, or takes the rejection back. Lights which were not found
/// have nothing to reject.
pub fn change_for(light: &CaptureLightDetection) -> Option<Change> {
    match mark_of(light)? {
        Mark::Found => Some(Change::Reject(light.index)),
        Mark::Rejected => Some(Change::Restore(light.index)),
        Mark::NotFound => None,
    }
}

/// The light nearest to `tap` (in picture pixels) among those with something to change, if it is
/// within `radius` pixels.
pub fn light_at<'a>(
    lights: &'a [CaptureLightDetection],
    tap: (f64, f64),
    radius: f64,
) -> Option<&'a CaptureLightDetection> {
    lights
        .iter()
        .filter(|light| change_for(light).is_some())
        .map(|light| {
            let distance = (light.x as f64 - tap.0).hypot(light.y as f64 - tap.1);
            (distance, light)
        })
        .filter(|(distance, _)| *distance <= radius)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, light)| light)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(index: usize, x: usize, y: usize) -> CaptureLightDetection {
        CaptureLightDetection {
            index,
            x,
            y,
            confidence: 0.9,
            detected: true,
            skipped: false,
            rejected: false,
        }
    }

    #[test]
    fn pictures_are_scaled_to_the_long_side_and_never_enlarged() {
        assert_eq!(fit_within(4000, 3000, 1920), (1920, 1440));
        assert_eq!(fit_within(3000, 4000, 1920), (1440, 1920));
        assert_eq!(fit_within(1920, 1080, 1920), (1920, 1080));
        assert_eq!(fit_within(640, 480, 1920), (640, 480));
        assert_eq!(fit_within(10_000, 1, 1920), (1920, 1));
        assert_eq!(fit_within(0, 0, 1920), (0, 0));
    }

    #[test]
    fn the_picture_fits_and_is_centred() {
        let whole = Viewport::fit((400.0, 800.0), (1920.0, 1080.0));
        assert!((whole.scale - 400.0 / 1920.0).abs() < 1e-9);
        assert!((whole.x).abs() < 1e-9);
        let (_, bottom) = whole.to_screen((0.0, 1080.0));
        assert!((bottom - (800.0 + 1080.0 * whole.scale) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_finger() {
        let whole = Viewport::fit((400.0, 800.0), (1920.0, 1080.0));
        let around = (123.0, 456.0);
        let before = whole.to_picture(around);

        let zoomed = whole.zoom(3.0, around, whole);

        assert!((zoomed.scale - whole.scale * 3.0).abs() < 1e-9);
        let after = zoomed.to_picture(around);
        assert!((before.0 - after.0).abs() < 1e-6 && (before.1 - after.1).abs() < 1e-6);
    }

    #[test]
    fn the_zoom_has_limits() {
        let whole = Viewport::fit((400.0, 800.0), (1920.0, 1080.0));
        assert_eq!(whole.zoom(0.1, (0.0, 0.0), whole).scale, whole.scale);
        let most = whole.zoom(1000.0, (0.0, 0.0), whole).scale;
        assert!((most - whole.scale * MAX_ZOOM).abs() < 1e-9);
    }

    #[test]
    fn marks_tell_found_missing_and_rejected_lights_apart() {
        let mut l = light(0, 1, 1);
        assert_eq!(mark_of(&l), Some(Mark::Found));
        l.rejected = true;
        assert_eq!(mark_of(&l), Some(Mark::Rejected));
        l.rejected = false;
        l.detected = false;
        assert_eq!(mark_of(&l), Some(Mark::NotFound));
        l.skipped = true;
        assert_eq!(mark_of(&l), None);
    }

    #[test]
    fn a_tap_toggles_a_detection_and_ignores_the_rest() {
        let mut l = light(7, 1, 1);
        assert_eq!(change_for(&l), Some(Change::Reject(7)));
        l.rejected = true;
        assert_eq!(change_for(&l), Some(Change::Restore(7)));
        l.rejected = false;
        l.detected = false;
        assert_eq!(change_for(&l), None);
    }

    #[test]
    fn the_nearest_light_within_reach_is_hit() {
        let mut missing = light(2, 100, 100);
        missing.detected = false;
        let lights = [light(0, 100, 100), light(1, 130, 100), missing];

        assert_eq!(
            light_at(&lights, (118.0, 100.0), 20.0).map(|l| l.index),
            Some(1)
        );
        // The missing light, which is nearest, has nothing to change.
        assert_eq!(
            light_at(&lights, (100.0, 101.0), 20.0).map(|l| l.index),
            Some(0)
        );
        assert!(light_at(&lights, (300.0, 300.0), 20.0).is_none());
    }
}
