//! How close `compute_3d` gets to the true positions of simulated trees, also when some of the
//! detections are wrong. Distances are in the units of the simulated tree, which is 2 high.

use nalgebra::Vector3;
use rustmas_light_detection::{Detection, NOT_DETECTED, compute_3d};

const TREES: usize = 20;
const LIGHTS: usize = 350;

#[test]
fn wrong_detections_hardly_move_the_lights() {
    for strays in [0.0, 0.025, 0.1] {
        let mut random = Random(7);
        let mut distances = Vec::new();
        for _ in 0..TREES {
            let Simulated { truth, views } = simulate(&mut random, LIGHTS, strays);
            let positions = compute_3d(&views[0], &views[1], &views[2], &views[3]).unwrap();
            let points: Vec<_> = positions.iter().map(|position| position.inner).collect();
            distances.extend(errors(&points, &truth));
        }
        let far = distances.iter().filter(|distance| **distance > 0.1).count();
        let far = far as f64 / distances.len() as f64;
        let median = quantile(&mut distances, 0.5);
        // Measured: median 0.011 to 0.013 and up to 0.5% far; without taking out perspective
        // 0.013 to 0.016 and 2%. The old computation had 0.09 and 47% with a tenth of the
        // detections wrong.
        assert!(median < 0.02, "{strays} wrong: median {median}");
        assert!(
            far < 0.01,
            "{strays} wrong: {far} of the lights are far off"
        );
    }
}

#[test]
#[ignore = "prints how long the largest session takes"]
fn times_the_most_lights() {
    let Simulated { views, .. } = simulate(&mut Random(7), 21_845, 0.025);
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

/// Distances after moving and scaling `points` onto `truth`, by medians: neither computation
/// knows the true center or size.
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
/// around it: 3 to 6 from its axis, not quite at the same height, distance and angle. `strays` is
/// the share of all detections which are somewhere else in the picture.
fn simulate(random: &mut Random, lights: usize, strays: f64) -> Simulated {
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

    let (distance, height) = (random.between(3.0, 6.0), random.between(-0.5, 0.5));
    let views = std::array::from_fn(|view| {
        let distance = distance * random.between(0.95, 1.05);
        let height = height + random.between(-0.05, 0.05);
        let (sin, cos) = random.between(-5f64, 5.0).to_radians().sin_cos();
        (0..lights)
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
                if random.uniform() < strays {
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
                if random.uniform() < hidden {
                    return NOT_DETECTED;
                }
                let scale = 425.0 * distance / (distance - near);
                Detection {
                    inner: (
                        (960.0 + across * scale + 2.0 * random.normal()) as usize,
                        (540.0 - height * 425.0 - (p.y - height) * scale + 2.0 * random.normal())
                            as usize,
                    ),
                    confidence: random.between(0.5, 0.95),
                }
            })
            .collect()
    });
    Simulated { truth, views }
}
