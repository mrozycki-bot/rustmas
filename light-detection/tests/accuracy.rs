//! How close `compute_3d` gets to the true positions of simulated trees, also when some of the
//! detections are wrong. Distances are in the units of the simulated tree, which is 2 high.

use nalgebra::{Matrix3, Rotation3, Vector3};
use rustmas_light_detection::{
    Detection, NOT_DETECTED, View, compute_3d, compute_3d_and_order, compute_3d_around_trunk,
};

const TREES: usize = 20;
const LIGHTS: usize = 350;

#[test]
fn wrong_detections_hardly_move_the_lights() {
    for strays in [0.0, 0.025, 0.1] {
        let mut random = Random(7);
        let mut distances = Vec::new();
        for _ in 0..TREES {
            let Simulated { truth, views } = simulate(&mut random, LIGHTS, strays, 15.0);
            let positions = compute_3d(&views[0], &views[1], &views[2], &views[3]).unwrap();
            let points: Vec<_> = positions.iter().map(|position| position.inner).collect();
            distances.extend(errors(&points, &truth));
        }
        let far = distances.iter().filter(|distance| **distance > 0.1).count();
        let far = far as f64 / distances.len() as f64;
        let median = quantile(&mut distances, 0.5);
        // Measured: median 0.008 to 0.010 and up to 0.5% far. Taking all cameras for straight and
        // equally far away gives 0.027 to 0.036 and up to 9%.
        assert!(median < 0.015, "{strays} wrong: median {median}");
        assert!(
            far < 0.01,
            "{strays} wrong: {far} of the lights are far off"
        );
    }
}

#[test]
fn the_order_of_the_views_does_not_matter() {
    let mut random = Random(11);
    for lights in [40, 70, 150] {
        for strays in [0.0, 0.1] {
            for _ in 0..5 {
                let Simulated { views, .. } = simulate(&mut random, lights, strays, 15.0);
                let [front, right, back, left] = views.each_ref().map(|view| &view[..]);
                let (positions, order) = compute_3d_and_order(front, right, back, left).unwrap();
                assert_eq!(order, [View::Front, View::Right, View::Back, View::Left]);
                // The other way around the tree.
                let (swapped, order) = compute_3d_and_order(front, left, back, right).unwrap();
                assert_eq!(order, [View::Front, View::Left, View::Back, View::Right]);
                assert_eq!(swapped, positions);
                // At random, or by an app which asks for them in another order.
                let (mixed, order) = compute_3d_and_order(front, back, left, right).unwrap();
                assert_eq!(order, [View::Front, View::Left, View::Right, View::Back]);
                assert_eq!(mixed, positions);
            }
        }
    }
}

/// Two lights at the trunk (at x = 0.2, z = -0.15) are left out of the views and used as marks.
#[test]
fn the_trunk_is_put_in_the_middle() {
    let mut random = Random(5);
    let mut distances = Vec::new();
    for tree in 0..TREES {
        let crooked = if tree < TREES / 2 { 0.0 } else { 15.0 };
        let simulated = simulate_with(&mut random, LIGHTS, 0.025, crooked, |truth| {
            // Heights at which one could tap the trunk in different pictures.
            truth.push(Vector3::new(0.2, -0.95, -0.15));
            truth.push(Vector3::new(0.2, 0.7, -0.15));
        });
        let marks: [[(usize, usize); 2]; 4] =
            std::array::from_fn(|view| [0, 1].map(|i| simulated.views[view][LIGHTS + i].inner));
        let views = simulated.views.each_ref().map(|view| &view[..LIGHTS]);
        let plain = compute_3d_around_trunk(views, [None; 4]).unwrap();
        assert!(!plain.trunk_x && !plain.trunk_z);

        // The marks move the tree sideways, and change nothing else.
        let trunk = [Some(marks[0][0]), Some(marks[1][1]), None, None];
        let tree = compute_3d_around_trunk(views, trunk).unwrap();
        assert!(tree.trunk_x && tree.trunk_z);
        let offset = plain.positions[0].inner - tree.positions[0].inner;
        assert!(offset.y.abs() < 1e-9);
        for (before, after) in plain.positions.iter().zip(&tree.positions) {
            assert!((before.inner - after.inner - offset).norm() < 1e-9);
        }

        // How far the result is from the simulated tree with its trunk moved to the middle. Crooked
        // cameras also turn the whole tree a little, which would count here.
        if crooked == 0.0 {
            let off = [0, 2].map(|axis| {
                let lights = tree.positions.iter().zip(&simulated.truth);
                let mut differences: Vec<f64> = lights
                    .map(|(p, t)| p.inner[axis] - (t[axis] - simulated.truth[LIGHTS][axis]))
                    .collect();
                quantile(&mut differences, 0.5)
            });
            distances.push(off[0].hypot(off[1]));
        }

        // The marks belong to their pictures, also if those were taken in another order.
        let [front, right, back, left] = views;
        let swapped =
            compute_3d_around_trunk([front, left, back, right], [trunk[0], None, None, trunk[1]])
                .unwrap();
        assert_eq!(swapped.positions, tree.positions);

        // One mark tells one axis.
        let only_side =
            compute_3d_around_trunk(views, [None, None, None, Some(marks[3][0])]).unwrap();
        assert!(!only_side.trunk_x && only_side.trunk_z);
        assert!((only_side.positions[0].inner.x - plain.positions[0].inner.x).abs() < 1e-9);
        assert!((only_side.positions[0].inner.z - plain.positions[0].inner.z).abs() > 0.02);
    }
    let worst = quantile(&mut distances, 1.0);
    let median = quantile(&mut distances, 0.5);
    assert!(
        median < 0.03 && worst < 0.08,
        "median {median}, worst {worst}"
    );
}

#[test]
#[ignore = "prints how long the largest session takes"]
fn times_the_most_lights() {
    let Simulated { views, .. } = simulate(&mut Random(7), 21_845, 0.025, 15.0);
    let started = std::time::Instant::now();
    compute_3d(&views[0], &views[1], &views[2], &views[3]).unwrap();
    println!("{:?}", started.elapsed());
}

fn quantile(values: &mut [f64], q: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * q).round() as usize]
}

/// Distances after moving, scaling and turning `points` onto `truth`: the computation can't know
/// the true center or size, nor which way is exactly up or to the front if the cameras were crooked.
fn errors(points: &[Vector3<f64>], truth: &[Vector3<f64>]) -> Vec<f64> {
    let center = |points: &[Vector3<f64>]| {
        Vector3::from_fn(|axis, _| {
            quantile(&mut points.iter().map(|p| p[axis]).collect::<Vec<_>>(), 0.5)
        })
    };
    let (from, to) = (center(points), center(truth));
    let mut ratios: Vec<f64> = points
        .iter()
        .zip(truth)
        .map(|(p, t)| (t - to).norm() / (p - from).norm().max(1e-9))
        .collect();
    let scale = quantile(&mut ratios, 0.5);
    let moved: Vec<_> = points.iter().map(|p| (p - from) * scale).collect();
    // The best rotation (Kabsch), of the points which are about right.
    let mut products = Matrix3::zeros();
    for (p, t) in moved.iter().zip(truth) {
        if (p - (t - to)).norm() < 0.2 {
            products += (t - to) * p.transpose();
        }
    }
    let svd = products.svd(true, true);
    let mut rotation = svd.u.unwrap() * svd.v_t.unwrap();
    if rotation.determinant() < 0.0 {
        // A mirrored tree must not pass as a turned one.
        rotation = Matrix3::identity();
    }
    let moved: Vec<_> = moved.iter().map(|p| rotation * p).collect();
    let mut offset = Vector3::zeros();
    for axis in 0..3 {
        let mut differences: Vec<f64> = moved
            .iter()
            .zip(truth)
            .map(|(p, t)| t[axis] - to[axis] - p[axis])
            .collect();
        offset[axis] = quantile(&mut differences, 0.5);
    }
    moved
        .iter()
        .zip(truth)
        .map(|(p, t)| (p + offset - (t - to)).norm())
        .collect()
}

/// SplitMix64, so that every run sees the same trees.
struct Random(u64);

impl Random {
    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + self.uniform() * (high - low)
    }

    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.uniform()).sum::<f64>() - 6.0
    }
}

struct Simulated {
    truth: Vec<Vector3<f64>>,
    views: [Vec<Detection>; 4],
}

/// A string wound around a cone 2 high, photographed by a camera which is moved by hand
/// around it: 3 to 6 from its axis, at slightly different heights and distances, up to `crooked`
/// degrees off in every angle. `strays` is the share of all detections which are somewhere else in the picture.
fn simulate(random: &mut Random, lights: usize, strays: f64, crooked: f64) -> Simulated {
    simulate_with(random, lights, strays, crooked, |_| ())
}

/// Like [`simulate`]. The points which `extra` adds are always seen, where they really are.
fn simulate_with(
    random: &mut Random,
    lights: usize,
    strays: f64,
    crooked: f64,
    extra: impl Fn(&mut Vec<Vector3<f64>>),
) -> Simulated {
    let mut truth = Vec::new();
    let mut angle = 0.0;
    let mut wobble = (0.0, 0.0);
    for i in 0..lights {
        let height = -1.0 + 1.9 * i as f64 / lights as f64;
        let radius = 0.65 * (1.0 - height) / 2.0 + 0.03;
        // Mostly even steps, sometimes a stretch without lights.
        let step = if random.uniform() < 0.02 { 0.35 } else { 0.07 };
        angle += step / radius.max(0.1);
        wobble.0 = 0.6 * wobble.0 + 0.02 * random.normal();
        wobble.1 = 0.6 * wobble.1 + 0.02 * random.normal();
        let radius = radius * random.between(0.8, 1.0) + wobble.0;
        let (sin, cos) = angle.sin_cos();
        truth.push(Vector3::new(radius * cos, height + wobble.1, radius * sin));
    }
    extra(&mut truth);

    let (distance, height) = (random.between(3.0, 6.0), random.between(-0.5, 0.5));
    let views = std::array::from_fn(|view| {
        let distance = distance * random.between(0.95, 1.05);
        let height = height + random.between(-0.05, 0.05);
        let (sin, cos) = random.between(-crooked, crooked).to_radians().sin_cos();
        let mut angle = || random.between(-crooked, crooked).to_radians();
        let pointed = Rotation3::from_euler_angles(angle() / 3.0, angle() / 3.0, angle() / 2.0);
        (0..truth.len())
            .map(|light| {
                let p = truth[light];
                let p = Vector3::new(p.x * cos - p.z * sin, p.y, p.x * sin + p.z * cos);
                // Horizontal in the picture, and towards the camera.
                let (across, near) = match view {
                    0 => (p.x, -p.z),
                    1 => (p.z, p.x),
                    2 => (-p.x, p.z),
                    _ => (-p.z, -p.x),
                };
                if light < lights && random.uniform() < strays {
                    let confidence = if random.uniform() < 0.1 {
                        random.between(0.5, 0.85)
                    } else {
                        random.between(0.31, 0.5)
                    };
                    return Detection {
                        inner: (
                            random.between(200.0, 1700.0) as usize,
                            random.between(20.0, 1060.0) as usize,
                        ),
                        confidence,
                    };
                }
                let hidden = if near < -0.1 { 0.25 } else { 0.05 };
                if light < lights && random.uniform() < hidden {
                    return NOT_DETECTED;
                }
                // The camera points at the middle of the tree, except for `pointed`.
                let seen = pointed * Vector3::new(across, height - p.y, distance - near);
                let scale = 425.0 * distance / seen.z;
                Detection {
                    inner: (
                        (960.0 + seen.x * scale + 2.0 * random.normal()) as usize,
                        (540.0 - height * 425.0 + seen.y * scale + 2.0 * random.normal()) as usize,
                    ),
                    confidence: random.between(0.5, 0.95),
                }
            })
            .collect()
    });
    Simulated { truth, views }
}
