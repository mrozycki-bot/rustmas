//! Computes 3D positions from the detections of four views, some of which are wrong: reflections,
//! or something which moved. The old configurator compared each light with its neighbours only,
//! which removed many good detections with the wrong ones, and kept some of those.
//!
//! How wrong detections are found, and kept from doing harm:
//! - Outliers of a view are found along the whole string, not by looking at one neighbour: the
//!   best chain of lights is kept, where a long step costs something and leaving out a light costs
//!   its confidence. A stray light needs two long steps (there and back), a real long step of the
//!   string only one, and a stray doesn't take its neighbours with it.
//! - The views are scaled to each other by the heights of the lights they share, not by their
//!   bounding boxes, which a single stray stretches. For the same reason the size of the tree comes
//!   from positions which two views confirm.
//! - The views of a light are compared: all of them must agree on its height, and opposite ones on
//!   its horizontal position. When they don't, the largest agreeing group of views is kept.
//!
//! The effect of perspective is estimated from how much the views disagree about heights, and
//! taken out of the positions.

use nalgebra::Vector3;

use crate::compute::{
    Normalized, distance_2d, extrapolate_ends, interpolate_gaps, merge_perspectives, normalize,
};
use crate::{ComputeError, Detection, Position, View, WithConfidence};

const VIEWS: [View; 4] = [View::Front, View::Right, View::Back, View::Left];
/// Pairs of opposite views, as indices into [`VIEWS`].
const OPPOSITE: [(usize, usize); 2] = [(0, 2), (1, 3)];

/// A step is long beyond the median plus this many (robustly estimated) standard deviations.
const STEP_DEVIATIONS: f64 = 4.0;
/// The most one long step costs, in units of confidence of the lights it would take to avoid it.
const LONG_STEP_COST: f64 = 1.0;
/// Skipping more lights than this doesn't allow a longer step.
const MAX_GAP: usize = 10;
/// Views disagree beyond this many times the median disagreement: 3 standard deviations if the
/// disagreements are normally distributed.
const DISAGREEMENT_FACTOR: f64 = 4.5;
/// Smaller disagreements are always accepted. In units of the result, where a tree is 2 high.
const MIN_DISAGREEMENT: f64 = 0.02;
/// Views sharing fewer lights than this are not compared with each other.
const MIN_SHARED: usize = 8;

/// Bounds on work which grows with the square of the number of lights: how far back a chain looks
/// for its previous light, and how many lights the scale of a view is fitted to.
const MAX_LOOK_BACK: usize = 1000;
const MAX_FITTED: usize = 500;

const UNTRUSTED: f64 = 0.1;

/// Computes 3D positions from detections taken from four sides. Every view must list the same
/// lights in the same order, and a light that was not seen from a side is a
/// [`NOT_DETECTED`](crate::NOT_DETECTED) entry (or any other unconfident detection).
pub fn compute_3d(
    front: &[Detection],
    right: &[Detection],
    back: &[Detection],
    left: &[Detection],
) -> Result<Vec<Position>, ComputeError> {
    let (f, r, b, l) = (front.len(), right.len(), back.len(), left.len());
    if f != r || f != b || f != l {
        return Err(ComputeError::LengthMismatch {
            front: f,
            right: r,
            back: b,
            left: l,
        });
    }

    let views = trusted_views([front, right, back, left])?;
    let used = views.each_ref().map(|view| confident(view));

    let [front, right, back, left] = views;
    let merged = merge_perspectives(front, right, back, left);
    let merged = keep_best_chain(merged, |a, b| a.metric_distance(b));
    let located = confident(&merged);
    if !located.is_empty() && !located.contains(&true) {
        return Err(ComputeError::NoConfidentPosition {
            lights: located.len(),
        });
    }

    let mut positions = extrapolate_ends(interpolate_gaps(merged))?;
    fit_to_unit_box(&mut positions, &located, &used);
    Ok(positions)
}

/// The views in common units and without perspective, with the detections which seem wrong marked
/// as unconfident.
fn trusted_views(views: [&[Detection]; 4]) -> Result<[Vec<Normalized>; 4], ComputeError> {
    let mut normalized = Vec::with_capacity(4);
    for (view, detections) in VIEWS.into_iter().zip(views) {
        let detections = keep_best_chain(detections.to_vec(), distance_2d);
        normalized.push(normalize(view, &detections)?);
    }
    let mut views: [Vec<Normalized>; 4] = normalized.try_into().expect("four views");
    align_views(&mut views);
    let flat = without_perspective(&views);
    drop_disagreeing(&mut views, &flat);
    // Again, as a wrong detection from the side gives a light the wrong distance to the camera.
    // Without perspective the views can be aligned better.
    let mut views = without_perspective(&views);
    align_views(&mut views);
    Ok(views)
}

fn confident<T: Default>(points: &[WithConfidence<T>]) -> Vec<bool> {
    points.iter().map(|point| point.confident()).collect()
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let middle = values.len() / 2;
    let (_, median, _) = values.select_nth_unstable_by(middle, f64::total_cmp);
    Some(*median)
}

/// Marks everything outside the best chain of confident points as unconfident. The best chain
/// has the highest sum of confidences minus the cost of its long steps.
fn keep_best_chain<T, F>(mut points: Vec<WithConfidence<T>>, distance: F) -> Vec<WithConfidence<T>>
where
    T: Default,
    F: Fn(&T, &T) -> f64,
{
    let steps: Vec<f64> = points
        .windows(2)
        .filter(|pair| pair[0].confident() && pair[1].confident())
        .map(|pair| distance(&pair[0].inner, &pair[1].inner))
        .collect();
    let Some(typical) = median(steps.clone()) else {
        return points;
    };
    let deviation = median(steps.iter().map(|step| (step - typical).abs()).collect())
        .unwrap_or_default()
        * 1.4826;
    let limit = typical + STEP_DEVIATIONS * deviation;
    if limit <= 0.0 {
        return points;
    }

    let cost = |from: usize, to: usize| {
        let gap = (to - from).min(MAX_GAP);
        let allowed = limit + (gap - 1) as f64 * typical;
        let excess = distance(&points[from].inner, &points[to].inner) / allowed - 1.0;
        excess.clamp(0.0, 1.0) * LONG_STEP_COST
    };

    // For every confident point, the best chain which ends in it: (score, previous, itself).
    let mut chains: Vec<(f64, Option<usize>, usize)> = Vec::new();
    for (index, point) in points.iter().enumerate().filter(|(_, p)| p.confident()) {
        let (score, previous) = chains
            .iter()
            .enumerate()
            .skip(chains.len().saturating_sub(MAX_LOOK_BACK))
            .map(|(chain, &(score, _, end))| (score - cost(end, index), Some(chain)))
            .fold(
                (0.0, None),
                |best, next| {
                    if next.0 >= best.0 { next } else { best }
                },
            );
        chains.push((score + point.confidence, previous, index));
    }

    let mut keep = vec![false; points.len()];
    let mut next = (0..chains.len()).max_by(|&a, &b| chains[a].0.total_cmp(&chains[b].0));
    while let Some(chain) = next {
        let (_, previous, index) = chains[chain];
        keep[index] = true;
        next = previous;
    }
    for (point, keep) in points.iter_mut().zip(keep) {
        if point.confident() && !keep {
            point.confidence = UNTRUSTED;
        }
    }
    points
}

/// The positions of the lights both views see.
fn shared<'a>(
    a: &'a [Normalized],
    b: &'a [Normalized],
) -> impl Iterator<Item = ((f64, f64), (f64, f64))> + 'a {
    a.iter()
        .zip(b)
        .filter(|(a, b)| a.confident() && b.confident())
        .map(|(a, b)| (a.inner, b.inner))
}

/// Scales and shifts the views so that they agree on heights, and opposite views on horizontal
/// positions. Views which share too few lights stay as they are.
fn align_views(views: &mut [Vec<Normalized>; 4]) {
    let (reference, others) = views.split_first_mut().expect("four views");
    for view in others {
        if let Some((scale, shift)) = fit_heights(reference, view) {
            for point in view.iter_mut() {
                point.inner = (point.inner.0 * scale, point.inner.1 * scale + shift);
            }
        }
    }
    for (a, b) in OPPOSITE {
        // Opposite views see x mirrored, so the sum is 0 for views with the same center.
        let sums: Vec<f64> = shared(&views[a], &views[b])
            .map(|(a, b)| a.0 + b.0)
            .collect();
        if sums.len() < MIN_SHARED {
            continue;
        }
        let shift = median(sums).unwrap_or_default() / 2.0;
        for view in [a, b] {
            for point in &mut views[view] {
                point.inner.0 -= shift;
            }
        }
    }
}

/// The scale and shift which turn the heights of `view` into those of `reference`: the median
/// slope of all pairs of lights far enough apart (Theil-Sen), which strays hardly affect.
fn fit_heights(reference: &[Normalized], view: &[Normalized]) -> Option<(f64, f64)> {
    let heights: Vec<(f64, f64)> = shared(reference, view).map(|(r, v)| (r.1, v.1)).collect();
    if heights.len() < MIN_SHARED {
        return None;
    }
    let fitted: Vec<(f64, f64)> = heights
        .iter()
        .copied()
        .step_by(heights.len().div_ceil(MAX_FITTED))
        .collect();
    let mut slopes = Vec::new();
    for (i, a) in fitted.iter().enumerate() {
        for b in &fitted[i + 1..] {
            if (a.1 - b.1).abs() > 0.3 {
                slopes.push((a.0 - b.0) / (a.1 - b.1));
            }
        }
    }
    let scale = median(slopes).filter(|scale| *scale > 0.0)?;
    let shift = median(heights.iter().map(|(r, v)| r - v * scale).collect())?;
    Some((scale, shift))
}

/// How much all pairs of views disagree: about heights, and for opposite views about horizontal
/// positions.
fn disagreements(views: &[Vec<Normalized>; 4]) -> (Vec<f64>, Vec<f64>) {
    let (mut heights, mut horizontal) = (Vec::new(), Vec::new());
    for a in 0..4 {
        for b in a + 1..4 {
            heights.extend(shared(&views[a], &views[b]).map(|(a, b)| (a.1 - b.1).abs()));
        }
    }
    for (a, b) in OPPOSITE {
        horizontal.extend(shared(&views[a], &views[b]).map(|(a, b)| (a.0 + b.0).abs()));
    }
    (heights, horizontal)
}

/// The views with the effect of perspective taken out: a light nearer to the camera appears further
/// from the middle of the picture. How near a light is comes from the views from the sides; the
/// distance of the camera and its height are those for which the views agree best about heights.
/// Lights not seen from the sides stay as they are, and so do views which share too few lights.
fn without_perspective(views: &[Vec<Normalized>; 4]) -> [Vec<Normalized>; 4] {
    let middle = |light: usize, a: usize, b: usize| {
        let seen = |view: usize| {
            let point = &views[view][light];
            point.confident().then_some(point.inner.0)
        };
        match (seen(a), seen(b)) {
            (Some(a), Some(b)) => (a - b) / 2.0,
            (Some(a), None) => a,
            (None, Some(b)) => -b,
            (None, None) => 0.0,
        }
        // The tree is 2 high, and hardly wider.
        .clamp(-1.0, 1.0)
    };
    let near: Vec<[f64; 4]> = (0..views[0].len())
        .map(|light| {
            let (x, z) = (middle(light, 0, 2), middle(light, 1, 3));
            [-z, x, z, -x]
        })
        .collect();
    let flatten = |inverse_distance: f64, camera_height: f64| -> [Vec<Normalized>; 4] {
        std::array::from_fn(|view| {
            let points = views[view].iter().zip(&near);
            points
                .map(|(point, near)| {
                    let shrink = 1.0 - near[view] * inverse_distance;
                    let (x, y) = point.inner;
                    Normalized {
                        inner: (x * shrink, camera_height + (y - camera_height) * shrink),
                        confidence: point.confidence,
                    }
                })
                .collect()
        })
    };

    let mut best = (f64::INFINITY, views.clone());
    if disagreements(views).0.len() < MIN_SHARED {
        return best.1;
    }
    // From infinitely far to 2 from the axis of the tree, which is 2 high.
    for inverse_distance in (0..=20).map(|step| f64::from(step) * 0.025) {
        for camera_height in (-5..=5).map(|step| f64::from(step) * 0.2) {
            let flat = flatten(inverse_distance, camera_height);
            let Some(typical) = median(disagreements(&flat).0) else {
                return flat;
            };
            if typical < best.0 {
                best = (typical, flat);
            }
        }
    }
    best.1
}

/// How far two views may disagree, given all their disagreements.
fn disagreement_limit(disagreements: Vec<f64>) -> f64 {
    if disagreements.len() < MIN_SHARED {
        return f64::INFINITY;
    }
    let typical = median(disagreements).unwrap_or_default();
    (typical * DISAGREEMENT_FACTOR).max(MIN_DISAGREEMENT)
}

/// Keeps, for every light, the group of views which agree with each other and are most credible.
/// They are compared by their positions in `flat`.
fn drop_disagreeing(views: &mut [Vec<Normalized>; 4], flat: &[Vec<Normalized>; 4]) {
    let (heights, horizontal) = disagreements(flat);
    let height_limit = disagreement_limit(heights);
    let horizontal_limit = disagreement_limit(horizontal);

    let credibility = views.each_ref().map(|view| credibility(view));
    for light in 0..views[0].len() {
        let agree = |a: usize, b: usize| {
            let (pa, pb) = (flat[a][light].inner, flat[b][light].inner);
            (pa.1 - pb.1).abs() <= height_limit
                && (!OPPOSITE.contains(&(a, b)) || (pa.0 + pb.0).abs() <= horizontal_limit)
        };
        let members = |group: u8| (0..4).filter(move |view| group & (1 << view) != 0);
        let best = (0u8..16)
            .filter(|&group| {
                members(group).all(|a| {
                    views[a][light].confident()
                        && members(group).filter(|&b| b > a).all(|b| agree(a, b))
                })
            })
            .max_by(|&a, &b| {
                let score = |group| -> f64 { members(group).map(|v| credibility[v][light]).sum() };
                score(a).total_cmp(&score(b))
            })
            .unwrap_or(0);
        for (index, view) in views.iter_mut().enumerate() {
            if view[light].confident() && best & (1 << index) == 0 {
                view[light].confidence = UNTRUSTED;
            }
        }
    }
}

/// The confidence of every light, less the further it is from the middle of its neighbours.
fn credibility(view: &[Normalized]) -> Vec<f64> {
    let distance =
        |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let nearest = |light: Option<&Normalized>| light.map(|light| light.inner);
    let deviations: Vec<Option<f64>> = (0..view.len())
        .map(|light| {
            let before = nearest(view[..light].iter().rfind(|p| p.confident()))?;
            let after = nearest(view[light + 1..].iter().find(|p| p.confident()))?;
            let middle = ((before.0 + after.0) / 2.0, (before.1 + after.1) / 2.0);
            view[light]
                .confident()
                .then(|| distance(view[light].inner, middle))
        })
        .collect();
    let typical = median(deviations.iter().flatten().copied().collect())
        .unwrap_or_default()
        .max(1e-6);
    view.iter()
        .zip(deviations)
        .map(|(light, deviation)| {
            light.confidence / (1.0 + deviation.unwrap_or(typical) / typical / 3.0)
        })
        .collect()
}

/// Centers the tree on its bounding box and scales the longest side of the box to 2.
///
/// The box is that of the positions which two views confirm: heights always are, but a horizontal
/// position only if both opposite views see the light. A stray seen by one of them alone would
/// otherwise shrink the whole tree. Lights outside of the box stay outside.
fn fit_to_unit_box(positions: &mut [Position], located: &[bool], used: &[Vec<bool>; 4]) {
    let range = |axis: usize| {
        let values = |confirmed: bool| {
            let opposite = if axis == 0 { OPPOSITE[0] } else { OPPOSITE[1] };
            (0..positions.len())
                .filter(|&light| located[light])
                .filter(|&light| {
                    !confirmed || axis == 1 || used[opposite.0][light] && used[opposite.1][light]
                })
                .map(|light| positions[light].inner[axis])
                .collect::<Vec<f64>>()
        };
        let confirmed = values(true);
        let values = if confirmed.len() < MIN_SHARED {
            values(false)
        } else {
            confirmed
        };
        let low = values.iter().copied().fold(f64::INFINITY, f64::min);
        let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (low, high)
    };
    let ranges = [range(0), range(1), range(2)];
    let size = ranges
        .iter()
        .map(|(low, high)| high - low)
        .fold(0.0, f64::max);
    if size <= 0.0 || !size.is_finite() {
        return;
    }
    let center = Vector3::from_iterator(ranges.iter().map(|(low, high)| (low + high) / 2.0));
    for position in positions {
        position.inner = (position.inner - center) * (2.0 / size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(length: usize) -> Vec<Detection> {
        (0..length)
            .map(|i| Detection {
                // Steps of 10 and 11 pixels.
                inner: (100 + i * 10 + i / 2, 200),
                confidence: 0.8,
            })
            .collect()
    }

    fn removed(points: Vec<Detection>) -> Vec<usize> {
        let kept = keep_best_chain(points, distance_2d);
        (0..kept.len()).filter(|&i| !kept[i].confident()).collect()
    }

    #[test]
    fn a_stray_is_removed_without_its_neighbours() {
        let mut points = line(20);
        points[7].inner = (900, 900);
        assert_eq!(removed(points), [7]);
    }

    #[test]
    fn strays_at_the_ends_and_in_a_pair_are_removed() {
        let mut points = line(20);
        for light in [0, 9, 10, 19] {
            points[light].inner = (900, 900);
        }
        assert_eq!(removed(points), [0, 9, 10, 19]);
    }

    #[test]
    fn one_long_step_of_the_string_is_kept() {
        let mut points = line(20);
        for point in &mut points[10..] {
            point.inner.1 += 500;
        }
        assert_eq!(removed(points), [0usize; 0]);
    }

    #[test]
    fn a_view_which_contradicts_the_three_others_is_dropped() {
        // A straight string seen from four sides, with x = z.
        let side = |mirrored: bool| -> Vec<Detection> {
            (0..30)
                .map(|i| Detection {
                    inner: (
                        if mirrored { 700 - i * 5 } else { 100 + i * 5 },
                        100 + i * 20,
                    ),
                    confidence: 0.8,
                })
                .collect()
        };
        let (front, right, mut back, left) = (side(false), side(false), side(true), side(true));
        // Within the allowed step along the string, but too low for the other views.
        back[12].inner.1 += 60;
        let views = [&front[..], &right[..], &back[..], &left[..]];
        let views = trusted_views(views).unwrap();
        let trusted = views.each_ref().map(|view| view[12].confident());
        assert_eq!(trusted, [true, true, false, true]);
    }

    #[test]
    fn perspective_is_taken_out() {
        // A spiral seen from a distance of 4, in units of the result.
        let views: [Vec<Normalized>; 4] = std::array::from_fn(|view| {
            (0..100)
                .map(|i| {
                    let (sin, cos) = (f64::from(i) * 0.3).sin_cos();
                    let (x, z) = (0.5 * cos, 0.5 * sin);
                    let (across, near) = [(x, -z), (z, x), (-x, z), (-z, -x)][view];
                    let y = f64::from(i) / 50.0 - 1.0;
                    let scale = 4.0 / (4.0 - near);
                    Normalized {
                        inner: (across * scale, y * scale),
                        confidence: 1.0,
                    }
                })
                .collect()
        });
        let largest = |values: Vec<f64>| values.into_iter().fold(0.0, f64::max);
        assert!(largest(disagreements(&views).0) > 0.2);
        let (heights, horizontal) = disagreements(&without_perspective(&views));
        assert!(largest(heights) < 0.01);
        assert!(largest(horizontal) < 0.01);
    }

    #[test]
    fn a_stray_seen_by_one_view_only_does_not_shrink_the_tree() {
        let point = |x: f64, y: f64| Position {
            inner: Vector3::new(x, y, 0.0),
            confidence: 1.0,
        };
        let mut positions: Vec<Position> = (0..20)
            .map(|i| point(0.0, -2.0 + f64::from(i) * 4.0 / 19.0))
            .collect();
        positions[5].inner.x = 40.0;
        let mut used = std::array::from_fn(|_| vec![true; 20]);
        used[2][5] = false;
        fit_to_unit_box(&mut positions, &[true; 20], &used);
        assert!((positions[0].inner.y + 1.0).abs() < 1e-9);
        assert!((positions[19].inner.y - 1.0).abs() < 1e-9);
    }
}
