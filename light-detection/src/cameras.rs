//! Where the camera was for each of the four views, found from the lights alone.
//!
//! The camera is moved by hand around the tree, so the four views are neither exactly 90 degrees
//! apart nor taken from the same distance and height, and the camera may be tilted. A light seen
//! from three sides tells more than its position, so many such lights tell where the cameras
//! were: [`fit`] looks for the cameras and light positions which explain the detections best
//! (bundle adjustment by Levenberg-Marquardt).
//!
//! How well they explain them also tells whether the views are in the right order. In a wrong
//! order nearer lights would have to look smaller, or opposite views would not mirror each other:
//! see [`best_order`].

use std::array::from_fn;

use nalgebra::{Matrix3, Rotation3, SMatrix, SVector, Vector3};

use crate::compute::Normalized;

/// Four views, in the order front, right, back, left.
pub(crate) type Views = [Vec<Normalized>; 4];

/// Fewer lights than this seen from three sides are not enough to find the cameras.
const MIN_LIGHTS: usize = 20;
/// Only so many lights are used, spread over the string: more don't make the cameras better.
const MAX_LIGHTS: usize = 500;

/// Numbers which describe a camera: rotation (3), shift (2), scale and nearness.
const NUMBERS: usize = 7;
const ALL: usize = 4 * NUMBERS;

/// How strongly a camera is assumed to be a usual one: straight, and at a usual distance. It
/// decides what the detections can't tell, for example that the views are on average straight.
/// Without much perspective a turned camera looks almost like a skewed tree, and with a tenth of
/// this weight noise turns cameras which were straight. With ten times as much, crooked ones are
/// taken for straight. In between it hardly matters.
const PRIOR_WEIGHT: f64 = 2e-2;
const USUAL_NEARNESS: f64 = 0.3;
/// The nearest camera considered, 1.7 from the axis of the tree, which is 2 high.
const MAX_NEARNESS: f64 = 0.6;

/// Detections which are off by more than this have ever less influence. In the first steps, while
/// everything is still off, it is larger. In units of a view, which is 2 high.
const TOLERANCE: f64 = 0.015;
const FIRST_TOLERANCE: f64 = 0.05;
const FIRST_STEPS: usize = 10;
const MAX_STEPS: usize = 50;

/// An order of the views which explains them this many times worse than another is wrong.
const CLEARLY_WORSE: f64 = 2.0;
/// The given order is right if no camera is further from its place than this, in radians: half of
/// the way to the next side.
const MAX_TURN: f64 = std::f64::consts::FRAC_PI_4;
/// The possible orders of the views, as indices into the given ones. The front is what the user
/// says it is.
const ORDERS: [[usize; 4]; 6] = [
    [0, 1, 2, 3],
    [0, 3, 2, 1],
    [0, 1, 3, 2],
    [0, 2, 1, 3],
    [0, 2, 3, 1],
    [0, 3, 1, 2],
];

/// How a position (x right, y down, z away, seen from the front) looks from a view: across, down
/// and towards the camera.
fn seen_from(view: usize, p: &Vector3<f64>) -> Vector3<f64> {
    let (across, near) = match view {
        0 => (p.x, -p.z),
        1 => (p.z, p.x),
        2 => (-p.x, p.z),
        _ => (-p.z, -p.x),
    };
    Vector3::new(across, p.y, near)
}

/// The matrix of [`seen_from`].
fn turn(view: usize) -> Matrix3<f64> {
    Matrix3::from_columns(&[
        seen_from(view, &Vector3::x()),
        seen_from(view, &Vector3::y()),
        seen_from(view, &Vector3::z()),
    ])
}

#[derive(Debug, Clone)]
pub(crate) struct Camera {
    /// How the camera differs from one which looks straight at the tree from its side.
    rotation: Rotation3<f64>,
    shift: (f64, f64),
    scale: f64,
    /// 1 divided by the distance to the middle of the tree, 0 for a camera infinitely far away.
    nearness: f64,
}

impl Camera {
    fn usual() -> Self {
        Self {
            rotation: Rotation3::identity(),
            shift: (0.0, 0.0),
            scale: 1.0,
            nearness: USUAL_NEARNESS,
        }
    }

    /// Where a position, as [`seen_from`] this side, appears in the view.
    fn project(&self, seen: &Vector3<f64>) -> (f64, f64) {
        let q = self.rotation * seen;
        let scale = self.scale / (1.0 - self.nearness * q.z);
        ((q.x + self.shift.0) * scale, (q.y + self.shift.1) * scale)
    }

    /// The opposite of [`Camera::project`], for something this near to the camera.
    fn straighten(&self, (u, v): (f64, f64), near: f64) -> Option<(f64, f64)> {
        // Two linear equations in across and down, one for each axis of the view.
        let r = self.rotation.matrix();
        let (u, v) = (u / self.scale, v / self.scale);
        let row = |axis: usize, value: f64, shift: f64| {
            let factor = |column: usize| r[(axis, column)] + value * self.nearness * r[(2, column)];
            (factor(0), factor(1), value - shift - factor(2) * near)
        };
        let (a, b, e) = row(0, u, self.shift.0);
        let (c, d, f) = row(1, v, self.shift.1);
        let determinant = a * d - b * c;
        (determinant.abs() > 0.1)
            .then(|| ((e * d - b * f) / determinant, (a * f - e * c) / determinant))
    }

    fn moved(&self, step: &[f64]) -> Self {
        Self {
            rotation: Rotation3::new(Vector3::new(step[0], step[1], step[2])) * self.rotation,
            shift: (self.shift.0 + step[3], self.shift.1 + step[4]),
            scale: (self.scale + step[5]).max(0.1),
            nearness: (self.nearness + step[6]).clamp(0.0, MAX_NEARNESS),
        }
    }

    /// How far the numbers are from the usual ones.
    fn unusual(&self) -> [f64; NUMBERS] {
        let turned = self.rotation.scaled_axis();
        [
            turned.x,
            turned.y,
            turned.z,
            self.shift.0,
            self.shift.1,
            self.scale - 1.0,
            self.nearness - USUAL_NEARNESS,
        ]
    }
}

/// The cameras of the four views.
#[derive(Debug, Clone)]
pub(crate) struct Cameras([Camera; 4]);

impl Cameras {
    /// The views as cameras infinitely far away and exactly 90 degrees apart would have seen them.
    /// How near a light is to a camera comes from the views from the sides, or is taken as in the
    /// middle of the tree if there are none.
    pub(crate) fn straighten(&self, views: &Views) -> Views {
        let mut straight = views.clone();
        // A nearness which is slightly wrong makes positions wrong by much less, and those give a
        // better nearness.
        for _ in 0..4 {
            let positions: Vec<_> = (0..views[0].len())
                .map(|light| position(&straight, light))
                .collect();
            for (view, camera) in self.0.iter().enumerate() {
                for (light, position) in positions.iter().enumerate() {
                    let near = seen_from(view, position).z;
                    let point = &views[view][light];
                    if let Some(inner) = camera.straighten(point.inner, near) {
                        straight[view][light].inner = inner;
                    }
                }
            }
        }
        straight
    }
}

/// The position of a light, taking the views as straight. 0 for what no view tells.
fn position(views: &Views, light: usize) -> Vector3<f64> {
    let seen = |view: usize| {
        let point = &views[view][light];
        point.confident().then_some(point.inner)
    };
    let middle = |a: usize, b: usize| {
        let across = match (seen(a), seen(b)) {
            (Some(a), Some(b)) => (a.0 - b.0) / 2.0,
            (Some(a), None) => a.0,
            (None, Some(b)) => -b.0,
            (None, None) => 0.0,
        };
        // The tree is 2 high, and hardly wider.
        across.clamp(-1.0, 1.0)
    };
    let (sum, count) = (0..4)
        .filter_map(seen)
        .fold((0.0, 0), |(sum, count), (_, down)| (sum + down, count + 1));
    Vector3::new(middle(0, 2), sum / f64::from(count.max(1)), middle(1, 3))
}

/// A light used for finding the cameras: what the views saw, and where it is.
#[derive(Clone)]
struct Light {
    seen: [Option<(f64, f64)>; 4],
    position: Vector3<f64>,
}

/// The cameras which explain the views best, and how badly they still do: a mean of squared
/// errors in which large ones count less. `None` if too few lights are seen from three sides.
/// The views must be aligned with each other already.
pub(crate) fn fit(views: &Views) -> Option<(Cameras, f64)> {
    let useful: Vec<usize> = (0..views[0].len())
        .filter(|&light| views.iter().filter(|view| view[light].confident()).count() >= 3)
        .collect();
    if useful.len() < MIN_LIGHTS {
        return None;
    }
    let mut lights: Vec<Light> = useful
        .iter()
        .step_by(useful.len().div_ceil(MAX_LIGHTS))
        .map(|&light| Light {
            seen: from_fn(|view| {
                let point = &views[view][light];
                point.confident().then_some(point.inner)
            }),
            position: position(views, light),
        })
        .collect();

    let mut cameras: [Camera; 4] = from_fn(|_| Camera::usual());
    let mut damping = 1e-3;
    for step in 0..MAX_STEPS {
        let first = step < FIRST_STEPS;
        let tolerance = if first { FIRST_TOLERANCE } else { TOLERANCE };
        let before = cost(&cameras, &lights, tolerance);
        let equations = Equations::new(&cameras, &lights, tolerance);
        let mut better = None;
        while better.is_none() && damping < 1e6 {
            better = equations
                .solve(damping, &cameras, &lights)
                .map(|(cameras, lights)| (cost(&cameras, &lights, tolerance), cameras, lights))
                .filter(|(after, ..)| *after < before);
            damping *= if better.is_some() { 0.2 } else { 5.0 };
        }
        let Some((after, new_cameras, new_lights)) = better else {
            if first {
                damping = 1e-3;
                continue;
            }
            break;
        };
        (cameras, lights) = (new_cameras, new_lights);
        damping = damping.max(1e-9);
        if !first && before - after < 1e-6 * before {
            break;
        }
    }
    let count: usize = lights.iter().map(|l| l.seen.iter().flatten().count()).sum();
    let error = cost(&cameras, &lights, TOLERANCE) / count as f64;
    Some((Cameras(cameras), error))
}

/// Finds the order in which the views were really taken, front first. `arrange` puts the views in
/// an order and aligns them. `None` if there are too few lights to tell.
///
/// Mirrored orders explain the views much worse. From the others the cameras mostly find their
/// places by turning around the tree, so of the orders which explain the views well the right one is
/// that in which no camera had to turn much.
pub(crate) fn best_order(arrange: impl Fn([usize; 4]) -> Views) -> Option<[usize; 4]> {
    let fits: Vec<_> = ORDERS
        .into_iter()
        .filter_map(|order| {
            let (Cameras(cameras), error) = fit(&arrange(order))?;
            let turned = cameras.iter().map(|camera| camera.rotation.angle());
            Some((order, turned.fold(0.0, f64::max), error))
        })
        .collect();
    let least = fits.iter().map(|fit| fit.2).min_by(f64::total_cmp)?;
    let good = |fit: &&([usize; 4], f64, f64)| fit.2 <= least * CLEARLY_WORSE;
    let given = fits
        .iter()
        .filter(good)
        .find(|(order, turned, _)| *order == ORDERS[0] && *turned < MAX_TURN);
    let (order, ..) = given.or_else(|| {
        let good = fits.iter().filter(good);
        good.min_by(|a, b| a.1.total_cmp(&b.1))
    })?;
    Some(*order)
}

fn cost(cameras: &[Camera; 4], lights: &[Light], tolerance: f64) -> f64 {
    let squared = tolerance * tolerance;
    let errors: f64 = lights
        .iter()
        .flat_map(|light| {
            light.seen.iter().enumerate().filter_map(|(view, seen)| {
                let (u, v) = (*seen)?;
                let (x, y) = cameras[view].project(&seen_from(view, &light.position));
                Some(squared * (((u - x).powi(2) + (v - y).powi(2)) / squared).ln_1p())
            })
        })
        .sum();
    let unusual: f64 = cameras
        .iter()
        .flat_map(|camera| camera.unusual())
        .map(|number| number * number)
        .sum();
    errors + PRIOR_WEIGHT * unusual
}

/// The linear equations of one step. Each light only depends on the cameras, so the lights are
/// eliminated first, which leaves 28 equations for any number of lights.
struct Equations {
    cameras: SMatrix<f64, ALL, ALL>,
    cameras_right: SVector<f64, ALL>,
    lights: Vec<LightEquations>,
}

struct LightEquations {
    own: Matrix3<f64>,
    right: Vector3<f64>,
    shared: SMatrix<f64, ALL, 3>,
}

impl Equations {
    fn new(cameras: &[Camera; 4], lights: &[Light], tolerance: f64) -> Self {
        let mut all = SMatrix::<f64, ALL, ALL>::identity() * PRIOR_WEIGHT;
        let mut all_right = SVector::<f64, ALL>::zeros();
        for (view, camera) in cameras.iter().enumerate() {
            for (number, value) in camera.unusual().into_iter().enumerate() {
                all_right[view * NUMBERS + number] = -PRIOR_WEIGHT * value;
            }
        }
        let turns: [Matrix3<f64>; 4] = from_fn(turn);
        let light_equations = lights
            .iter()
            .map(|light| {
                let mut own = Matrix3::zeros();
                let mut right = Vector3::zeros();
                let mut shared = SMatrix::<f64, ALL, 3>::zeros();
                for (view, seen) in light.seen.iter().enumerate() {
                    let Some((u, v)) = *seen else { continue };
                    let camera = &cameras[view];
                    let to_camera = camera.rotation.matrix() * turns[view];
                    let q = to_camera * light.position;
                    let depth = 1.0 / (1.0 - camera.nearness * q.z);
                    let scale = camera.scale * depth;
                    let (across, down) = (q.x + camera.shift.0, q.y + camera.shift.1);
                    let errors = (u - across * scale, v - down * scale);
                    let weight = 1.0
                        / (1.0 + (errors.0.powi(2) + errors.1.powi(2)) / (tolerance * tolerance));
                    for (axis, value, error) in [(0, across, errors.0), (1, down, errors.1)] {
                        let mut by_place = Vector3::zeros();
                        by_place[axis] = scale;
                        by_place.z = value * scale * camera.nearness * depth;
                        let by_rotation = q.cross(&by_place);
                        let mut by_camera = SVector::<f64, NUMBERS>::zeros();
                        by_camera.fixed_rows_mut::<3>(0).copy_from(&by_rotation);
                        by_camera[3 + axis] = scale;
                        by_camera[5] = value * depth;
                        by_camera[6] = value * scale * depth * q.z;
                        let by_position = to_camera.transpose() * by_place;

                        let at = view * NUMBERS;
                        let mut block = all.fixed_slice_mut::<NUMBERS, NUMBERS>(at, at);
                        block += by_camera * by_camera.transpose() * weight;
                        let mut rows = all_right.fixed_rows_mut::<NUMBERS>(at);
                        rows += by_camera * (weight * error);
                        let mut rows = shared.fixed_rows_mut::<NUMBERS>(at);
                        rows += by_camera * by_position.transpose() * weight;
                        own += by_position * by_position.transpose() * weight;
                        right += by_position * (weight * error);
                    }
                }
                LightEquations { own, right, shared }
            })
            .collect();
        Self {
            cameras: all,
            cameras_right: all_right,
            lights: light_equations,
        }
    }

    /// The cameras and lights after a step, the shorter the higher the damping.
    fn solve(
        &self,
        damping: f64,
        cameras: &[Camera; 4],
        lights: &[Light],
    ) -> Option<([Camera; 4], Vec<Light>)> {
        let mut left = self.cameras;
        for i in 0..ALL {
            left[(i, i)] *= 1.0 + damping;
        }
        let mut right = self.cameras_right;
        let mut inverses = Vec::with_capacity(self.lights.len());
        for light in &self.lights {
            let mut own = light.own;
            for i in 0..3 {
                own[(i, i)] = own[(i, i)] * (1.0 + damping) + 1e-9;
            }
            let inverse = own.try_inverse()?;
            let eliminated = light.shared * inverse;
            left -= eliminated * light.shared.transpose();
            right -= eliminated * light.right;
            inverses.push(inverse);
        }
        let step = left.cholesky()?.solve(&right);
        let moved = from_fn(|view| cameras[view].moved(&step.as_slice()[view * NUMBERS..]));
        let lights = lights
            .iter()
            .zip(&self.lights)
            .zip(inverses)
            .map(|((light, equations), inverse)| Light {
                seen: light.seen,
                position: light.position
                    + inverse * (equations.right - equations.shared.transpose() * step),
            })
            .collect();
        Some((moved, lights))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WithConfidence;

    /// A spiral seen by cameras which are turned, tilted and rolled by up to 15 degrees, at
    /// different distances.
    fn spiral(lights: usize) -> Views {
        let positions: Vec<_> = (0..lights)
            .map(|i| {
                let part = i as f64 / lights as f64;
                let (sin, cos) = (i as f64 * 0.5).sin_cos();
                let radius = 0.6 * part + 0.05;
                Vector3::new(radius * cos, 2.0 * part - 1.0, radius * sin)
            })
            .collect();
        let camera = |tilt: f64, turn: f64, roll: f64, nearness: f64| Camera {
            rotation: Rotation3::new(Vector3::new(tilt, turn, roll).map(f64::to_radians)),
            shift: (0.05, -0.03),
            scale: 1.0,
            nearness,
        };
        let cameras = [
            camera(5.0, 3.0, -4.0, 0.3),
            camera(-3.0, -12.0, 2.0, 0.35),
            camera(0.0, 15.0, 5.0, 0.25),
            camera(4.0, -6.0, -3.0, 0.3),
        ];
        from_fn(|view| {
            let see = |position| WithConfidence {
                inner: cameras[view].project(&seen_from(view, position)),
                confidence: 1.0,
            };
            positions.iter().map(see).collect()
        })
    }

    #[test]
    fn straightening_undoes_projecting() {
        let camera = Camera {
            rotation: Rotation3::new(Vector3::new(0.1, -0.2, 0.05)),
            shift: (0.1, -0.2),
            scale: 0.9,
            nearness: 0.4,
        };
        let seen = camera.project(&Vector3::new(0.3, -0.7, 0.4));
        let (across, down) = camera.straighten(seen, 0.4).unwrap();
        assert!((across - 0.3).abs() < 1e-12);
        assert!((down + 0.7).abs() < 1e-12);
    }

    #[test]
    fn views_agree_after_straightening() {
        let views = spiral(100);
        let largest = |views: &Views| {
            let errors = (0..100).flat_map(|light| {
                let position = position(views, light);
                (0..4).map(move |view| {
                    let (across, down) = views[view][light].inner;
                    let seen = seen_from(view, &position);
                    (across - seen.x).hypot(down - seen.y)
                })
            });
            errors.fold(0.0, f64::max)
        };
        assert!(largest(&views) > 0.1);
        let (cameras, error) = fit(&views).unwrap();
        // Not 0, as cameras are assumed to be rather straight.
        assert!(error < 2e-5, "{error}");
        let largest = largest(&cameras.straighten(&views));
        assert!(largest < 0.02, "{largest}");
    }

    #[test]
    fn views_are_put_in_the_order_in_which_they_were_taken() {
        let views = spiral(100);
        for given in ORDERS {
            let order = best_order(|order| order.map(|view| views[given[view]].clone())).unwrap();
            assert_eq!(
                order.map(|view| given[view]),
                [0, 1, 2, 3],
                "given as {given:?}"
            );
        }
    }

    #[test]
    fn too_few_lights_do_not_tell_anything() {
        let views = spiral(MIN_LIGHTS - 1);
        assert!(fit(&views).is_none());
        assert_eq!(
            best_order(|order| order.map(|view| views[view].clone())),
            None
        );
    }
}
