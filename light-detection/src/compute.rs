//! The position math, ported from the configurator's `capture.rs`. Thresholds, integer
//! arithmetic and the order of floating point operations are kept as they were, so that the
//! results match the old code (see `tests/parity.rs`).

use itertools::Itertools;
use nalgebra::Vector3;

use crate::{ComputeError, Detection, MAX_PIXEL_COORDINATE, Position, View, WithConfidence};

/// A pixel position normalized to roughly [-1, 1], with the confidence it came with.
type Normalized = WithConfidence<(f64, f64)>;

const NOT_FOUND_3D: Position = WithConfidence {
    inner: Vector3::new(-1.0, -1.0, -1.0),
    confidence: 0.0,
};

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

    let front = normalize_view(View::Front, front)?;
    let right = normalize_view(View::Right, right)?;
    let back = normalize_view(View::Back, back)?;
    let left = normalize_view(View::Left, left)?;

    let positions = merge_perspectives(front, right, back, left);
    if !positions.is_empty() && positions.iter().all(|position| !position.confident()) {
        return Err(ComputeError::NoConfidentPosition {
            lights: positions.len(),
        });
    }
    let positions = interpolate_gaps(positions);
    let positions = mark_outliers_by_distance(positions, |a, b| a.metric_distance(b));
    let positions = interpolate_gaps(positions);
    extrapolate_ends(positions)
}

/// Computes 2D positions (a flat layout) from detections taken from one side. The result has
/// the same length and order as the input. The view named in errors is [`View::Front`].
pub fn compute_2d(front: &[Detection]) -> Result<Vec<Position>, ComputeError> {
    let normalized = normalize_view(View::Front, front)?;
    let positions = normalized
        .into_iter()
        .map(|point| WithConfidence {
            inner: Vector3::new(point.inner.0, -point.inner.1, 0.0),
            confidence: point.confidence,
        })
        .collect();
    let positions = interpolate_gaps(positions);
    extrapolate_ends(positions)
}

/// Subtracts `offset` from every point, which moves the tree's center to the origin.
pub fn center(points: &[(f64, f64, f64)], offset: (f64, f64, f64)) -> Vec<(f64, f64, f64)> {
    points
        .iter()
        .map(|&(x, y, z)| (x - offset.0, y - offset.1, z - offset.2))
        .collect()
}

fn distance_2d((x1, y1): &(usize, usize), (x2, y2): &(usize, usize)) -> f64 {
    ((*x1 as f64 - *x2 as f64).powi(2) + (*y1 as f64 - *y2 as f64).powi(2)).sqrt()
}

/// Removes outliers from one view (in pixels), then normalizes it.
fn normalize_view(view: View, detections: &[Detection]) -> Result<Vec<Normalized>, ComputeError> {
    normalize(
        view,
        &mark_outliers_by_distance(detections.to_vec(), distance_2d),
    )
}

/// Marks a point unconfident (0.1) when it is further from a confident neighbour than the mean
/// neighbour distance plus one standard deviation. Returns the points unchanged when fewer than
/// two neighbouring pairs are confident, because the deviation is undefined then.
fn mark_outliers_by_distance<T, F>(
    raw_points: Vec<WithConfidence<T>>,
    distance_fn: F,
) -> Vec<WithConfidence<T>>
where
    T: Default + Clone,
    F: Fn(&T, &T) -> f64,
{
    let distances = raw_points
        .iter()
        .tuple_windows()
        .filter(|(a, b)| a.confident() && b.confident())
        .map(|(a, b)| distance_fn(&a.inner, &b.inner))
        .collect_vec();
    if distances.len() < 2 {
        return raw_points;
    }

    let avg_distance = distances.iter().sum::<f64>() / distances.len() as f64;
    let stddev_distance = statistical::standard_deviation(distances.as_slice(), Some(avg_distance));
    let acceptable_distance = avg_distance + stddev_distance;

    [WithConfidence::default()]
        .into_iter()
        .chain(raw_points)
        .chain([WithConfidence::default()])
        .tuple_windows()
        .map(|(before, current, after)| {
            if before.confident()
                && distance_fn(&before.inner, &current.inner) > acceptable_distance
                || after.confident()
                    && distance_fn(&current.inner, &after.inner) > acceptable_distance
            {
                current.with_confidence(0.1)
            } else {
                current
            }
        })
        .collect()
}

/// Scales the pixels of one view so that the confident detections fit in [-1, 1] on the longer
/// axis, centered on their bounding box. Unconfident entries are scaled the same way and keep
/// their confidence.
fn normalize(view: View, raw_points: &[Detection]) -> Result<Vec<Normalized>, ComputeError> {
    // Checked first, on every detection: the arithmetic below assumes small pixel values.
    if let Some((light, point)) = raw_points.iter().enumerate().find(|(_, point)| {
        point.inner.0 > MAX_PIXEL_COORDINATE || point.inner.1 > MAX_PIXEL_COORDINATE
    }) {
        return Err(ComputeError::PixelOutOfRange {
            view,
            light,
            x: point.inner.0,
            y: point.inner.1,
        });
    }

    let confident = raw_points
        .iter()
        .filter(|point| point.confident())
        .map(|point| point.inner)
        .collect_vec();
    if confident.len() < 2 {
        return Err(ComputeError::NotEnoughDetections {
            view,
            found: confident.len(),
        });
    }

    let x_min = confident.iter().map(|p| p.0).min().unwrap_or_default();
    let x_max = confident.iter().map(|p| p.0).max().unwrap_or_default();
    let y_min = confident.iter().map(|p| p.1).min().unwrap_or_default();
    let y_max = confident.iter().map(|p| p.1).max().unwrap_or_default();
    let x_span = x_max - x_min;
    let y_span = y_max - y_min;

    if x_span == 0 && y_span == 0 {
        return Err(ComputeError::DetectionsOnOnePixel { view });
    }

    let scaling_factor = 2.0 / Ord::max(x_span, y_span) as f64;

    Ok(raw_points
        .iter()
        .map(|a| Normalized {
            inner: (
                (a.inner.0 as isize - x_min as isize - x_span as isize / 2) as f64 * scaling_factor,
                (a.inner.1 as isize - y_min as isize - y_span as isize / 2) as f64 * scaling_factor,
            ),
            confidence: a.confidence,
        })
        .collect())
}

/// Returns the confident pixel position, or `None` when the point is not trusted.
fn trusted(point: Normalized) -> Option<(f64, f64)> {
    point.confident().then_some(point.inner)
}

/// Combines the four views of one light into a 3D position. Each view contributes its own
/// coordinate: front gives +x, back -x, right +z, left -z, and every view gives -y (averaged).
/// Missing axes fall back to the single view that sees them, and a light with no x or no z
/// view is not found.
fn merge_point(
    front: Normalized,
    right: Normalized,
    back: Normalized,
    left: Normalized,
) -> Position {
    let front = trusted(front);
    let right = trusted(right);
    let back = trusted(back);
    let left = trusted(left);

    let ys = [front, right, back, left]
        .into_iter()
        .flatten()
        .map(|(_, y)| y)
        .collect_vec();
    if ys.is_empty() {
        return NOT_FOUND_3D;
    }
    let y = -ys.iter().sum::<f64>() / ys.len() as f64;

    let x = match (front.map(|p| p.0), back.map(|p| p.0)) {
        (Some(xp), Some(xn)) => (xp - xn) / 2.0,
        (Some(xp), None) => xp,
        (None, Some(xn)) => -xn,
        (None, None) => return NOT_FOUND_3D,
    };

    let z = match (right.map(|p| p.0), left.map(|p| p.0)) {
        (Some(zp), Some(zn)) => (zp - zn) / 2.0,
        (Some(zp), None) => zp,
        (None, Some(zn)) => -zn,
        (None, None) => return NOT_FOUND_3D,
    };

    Position {
        inner: Vector3::new(x, y, z),
        confidence: 1.0,
    }
}

/// Merges the four views, light by light. The views must have the same length.
fn merge_perspectives(
    front: Vec<Normalized>,
    right: Vec<Normalized>,
    back: Vec<Normalized>,
    left: Vec<Normalized>,
) -> Vec<Position> {
    front
        .into_iter()
        .zip(back)
        .zip(left.into_iter().zip(right))
        .map(|((front, back), (left, right))| merge_point(front, right, back, left))
        .collect()
}

/// Inclusive index ranges of maximal runs of unconfident points.
fn unconfident_runs(points: &[Position]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < points.len() {
        if points[index].confident() {
            index += 1;
            continue;
        }
        let start = index;
        while index + 1 < points.len() && !points[index + 1].confident() {
            index += 1;
        }
        runs.push((start, index));
        index += 1;
    }
    runs
}

/// Fills each inner run of unconfident points by linear interpolation between its neighbours.
/// The filled points take the confidence of the point before the run. Runs at the start or end
/// are left for [`extrapolate_ends`].
fn interpolate_gaps(mut points: Vec<Position>) -> Vec<Position> {
    for (start, end) in unconfident_runs(&points) {
        if start == 0 {
            continue;
        }
        if let (Some(before), Some(after)) =
            (points.get(start - 1).cloned(), points.get(end + 1).cloned())
        {
            let step = (after.inner - before.inner) / ((end - start + 2) as f64);
            let mut next = before;
            for point in &mut points[start..=end] {
                next.inner += step;
                *point = next.clone();
            }
        }
    }
    points
}

/// Extrapolates the leading unconfident run from the first two confident points after it. The
/// extrapolated points get confidence 0.5. Returns an error when fewer than two consecutive
/// confident points follow the run (or there are none).
fn extrapolate_beginning(mut points: Vec<Position>) -> Result<Vec<Position>, ComputeError> {
    let unconfident = points.iter().take_while(|p| !p.confident()).count();
    if unconfident == 0 {
        return Ok(points);
    }

    let good = points[unconfident..]
        .iter()
        .take_while(|p| p.confident())
        .take(2)
        .map(|p| p.inner)
        .collect_vec();
    if good.len() < 2 {
        return Err(ComputeError::NotEnoughToExtrapolate {
            unconfident,
            confident: good.len(),
        });
    }

    let first_good = good[0];
    let extrapolation_vector = good[0] - good[1];
    for (i, point) in points.iter_mut().take(unconfident).enumerate() {
        *point = WithConfidence {
            inner: first_good + (unconfident - i) as f64 * extrapolation_vector,
            confidence: 0.5,
        };
    }
    Ok(points)
}

/// Extrapolates unconfident runs at both ends of the chain.
fn extrapolate_ends(mut points: Vec<Position>) -> Result<Vec<Position>, ComputeError> {
    points = extrapolate_beginning(points)?;
    points.reverse();
    points = extrapolate_beginning(points)?;
    points.reverse();
    Ok(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NOT_DETECTED;

    const EPS: f64 = 1e-12;

    fn det(x: usize, y: usize) -> Detection {
        Detection {
            inner: (x, y),
            confidence: 1.0,
        }
    }

    fn pos(x: f64, y: f64, z: f64, confidence: f64) -> Position {
        Position {
            inner: Vector3::new(x, y, z),
            confidence,
        }
    }

    fn norm(x: f64, y: f64, confidence: f64) -> Normalized {
        Normalized {
            inner: (x, y),
            confidence,
        }
    }

    fn assert_vec(actual: &Vector3<f64>, expected: (f64, f64, f64)) {
        assert!(
            (actual[0] - expected.0).abs() < EPS
                && (actual[1] - expected.1).abs() < EPS
                && (actual[2] - expected.2).abs() < EPS,
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn merge_point_uses_both_sides_of_each_axis() {
        // front x 0.5, back x 0.1 -> x = 0.2; right z 0.3, left z 0.7 -> z = -0.2;
        // y = -(0.2 + 0.6 + 0.4 + 0.0) / 4 = -0.3
        let merged = merge_point(
            norm(0.5, 0.2, 1.0),
            norm(0.3, 0.6, 1.0),
            norm(0.1, 0.4, 1.0),
            norm(0.7, 0.0, 1.0),
        );
        assert!(merged.confident());
        assert_eq!(merged.confidence, 1.0);
        assert_vec(&merged.inner, (0.2, -0.3, -0.2));
    }

    #[test]
    fn merge_point_with_one_side_per_axis() {
        // Front and back see x, only left sees z: z = -0.7. y = -(0.2 + 0.4 + 0.0) / 3 = -0.2
        let merged = merge_point(
            norm(0.5, 0.2, 1.0),
            norm(9.0, 9.0, 0.0),
            norm(0.1, 0.4, 1.0),
            norm(0.7, 0.0, 1.0),
        );
        assert!(merged.confident());
        assert_vec(&merged.inner, (0.2, -0.2, -0.7));
    }

    #[test]
    fn merge_point_only_front_sees_x_and_no_z_is_not_found() {
        let merged = merge_point(
            norm(0.5, 0.2, 1.0),
            norm(0.0, 0.0, 0.0),
            norm(0.1, 0.4, 0.0),
            norm(0.0, 0.0, 0.0),
        );
        assert!(!merged.confident());
        assert_eq!(merged.confidence, 0.0);
        assert_vec(&merged.inner, (-1.0, -1.0, -1.0));
    }

    #[test]
    fn interpolate_fills_inner_gap_and_keeps_end_runs() {
        let points = vec![
            pos(0.0, 0.0, 0.0, 1.0),
            pos(0.0, 0.0, 0.0, 0.0),
            pos(0.0, 0.0, 0.0, 0.0),
            pos(3.0, 0.0, 0.0, 1.0),
            pos(9.0, 9.0, 9.0, 0.0),
        ];
        let out = interpolate_gaps(points);
        assert_vec(&out[1].inner, (1.0, 0.0, 0.0));
        assert_vec(&out[2].inner, (2.0, 0.0, 0.0));
        assert!(out[1].confident() && out[2].confident());
        // Leading and trailing runs are not touched by interpolation.
        assert_vec(&out[4].inner, (9.0, 9.0, 9.0));
        assert!(!out[4].confident());
    }

    #[test]
    fn interpolate_single_gap_uses_two_steps() {
        let points = vec![
            pos(0.0, 0.0, 0.0, 1.0),
            pos(0.0, 0.0, 0.0, 0.0),
            pos(2.0, 4.0, 0.0, 1.0),
        ];
        let out = interpolate_gaps(points);
        assert_vec(&out[1].inner, (1.0, 2.0, 0.0));
    }

    #[test]
    fn interpolated_points_take_the_confidence_of_the_point_before() {
        let points = vec![
            pos(0.0, 0.0, 0.0, 0.5),
            pos(0.0, 0.0, 0.0, 0.0),
            pos(2.0, 0.0, 0.0, 1.0),
        ];
        let out = interpolate_gaps(points);
        assert_eq!(out[1].confidence, 0.5);
    }

    #[test]
    fn extrapolate_one_leading_point() {
        let points = vec![
            pos(0.0, 0.0, 0.0, 0.0),
            pos(10.0, 0.0, 0.0, 1.0),
            pos(8.0, 0.0, 0.0, 1.0),
        ];
        let out = extrapolate_ends(points).unwrap();
        // vector = 10 - 8 = 2; first point = 10 + 1 * 2
        assert_vec(&out[0].inner, (12.0, 0.0, 0.0));
        assert_eq!(out[0].confidence, 0.5);
        assert_vec(&out[1].inner, (10.0, 0.0, 0.0));
        assert_eq!(out[1].confidence, 1.0);
    }

    #[test]
    fn extrapolate_two_leading_points() {
        let points = vec![
            pos(0.0, 0.0, 0.0, 0.0),
            pos(0.0, 0.0, 0.0, 0.0),
            pos(10.0, 0.0, 0.0, 1.0),
            pos(8.0, 0.0, 0.0, 1.0),
        ];
        let out = extrapolate_ends(points).unwrap();
        assert_vec(&out[0].inner, (14.0, 0.0, 0.0));
        assert_vec(&out[1].inner, (12.0, 0.0, 0.0));
    }

    #[test]
    fn extrapolate_trailing_point() {
        let points = vec![
            pos(8.0, 0.0, 0.0, 1.0),
            pos(10.0, 0.0, 0.0, 1.0),
            pos(0.0, 0.0, 0.0, 0.0),
        ];
        let out = extrapolate_ends(points).unwrap();
        assert_vec(&out[2].inner, (12.0, 0.0, 0.0));
        assert_eq!(out[2].confidence, 0.5);
    }

    #[test]
    fn extrapolate_needs_two_consecutive_confident_points() {
        let points = vec![pos(0.0, 0.0, 0.0, 0.0), pos(10.0, 0.0, 0.0, 1.0)];
        assert_eq!(
            extrapolate_ends(points),
            Err(ComputeError::NotEnoughToExtrapolate {
                unconfident: 1,
                confident: 1
            })
        );
    }

    #[test]
    fn extrapolate_trailing_single_point_is_an_error() {
        let points = vec![pos(8.0, 0.0, 0.0, 1.0), pos(0.0, 0.0, 0.0, 0.0)];
        assert_eq!(
            extrapolate_ends(points),
            Err(ComputeError::NotEnoughToExtrapolate {
                unconfident: 1,
                confident: 1
            })
        );
    }

    #[test]
    fn extrapolate_without_confident_points_is_an_error() {
        let points = vec![pos(0.0, 0.0, 0.0, 0.0), pos(0.0, 0.0, 0.0, 0.0)];
        assert_eq!(
            extrapolate_ends(points),
            Err(ComputeError::NotEnoughToExtrapolate {
                unconfident: 2,
                confident: 0
            })
        );
    }

    #[test]
    fn extrapolate_nothing_to_do_on_empty_or_confident_input() {
        assert!(extrapolate_ends(Vec::new()).unwrap().is_empty());
        let points = vec![pos(1.0, 2.0, 3.0, 1.0)];
        assert_eq!(extrapolate_ends(points.clone()).unwrap(), points);
    }

    #[test]
    fn normalize_hand_computed_with_integer_halving() {
        // x: 10..31 -> span 21, span / 2 = 10 (integer). y: 0..4 -> span 4. Scale = 2 / 21.
        let raw = vec![
            det(10, 0),
            det(31, 4),
            Detection {
                inner: (0, 0),
                confidence: 0.0,
            },
        ];
        let out = normalize(View::Front, &raw).unwrap();
        let scale = 2.0 / 21.0;
        assert!((out[0].inner.0 - (-10.0 * scale)).abs() < EPS);
        assert!((out[0].inner.1 - (-2.0 * scale)).abs() < EPS);
        assert!((out[1].inner.0 - (11.0 * scale)).abs() < EPS);
        assert!((out[1].inner.1 - (2.0 * scale)).abs() < EPS);
        // The unconfident placeholder is scaled like the others and keeps its confidence.
        assert!((out[2].inner.0 - (-20.0 * scale)).abs() < EPS);
        assert_eq!(out[2].confidence, 0.0);
    }

    #[test]
    fn normalize_with_fewer_than_two_confident_is_an_error() {
        assert_eq!(
            normalize(View::Right, &[det(1, 2), NOT_DETECTED]).map(|_| ()),
            Err(ComputeError::NotEnoughDetections {
                view: View::Right,
                found: 1
            })
        );
        assert_eq!(
            normalize(View::Back, &[NOT_DETECTED, NOT_DETECTED]).map(|_| ()),
            Err(ComputeError::NotEnoughDetections {
                view: View::Back,
                found: 0
            })
        );
    }

    #[test]
    fn normalize_with_all_detections_on_one_pixel_is_an_error() {
        assert_eq!(
            normalize(View::Left, &[det(5, 5), det(5, 5)]).map(|_| ()),
            Err(ComputeError::DetectionsOnOnePixel { view: View::Left })
        );
    }

    #[test]
    fn normalize_with_one_shared_axis_is_fine() {
        let out = normalize(View::Front, &[det(7, 0), det(7, 10)]).unwrap();
        assert!((out[0].inner.1 - (-1.0)).abs() < EPS);
        assert!((out[1].inner.1 - 1.0).abs() < EPS);
    }

    #[test]
    fn outliers_mark_the_jump_and_its_neighbours() {
        // Distances 1, 1, 1, 97: mean 25, sample deviation 48, threshold 73.
        let points: Vec<Detection> = [0, 1, 2, 3, 100].iter().map(|&x| det(x, 0)).collect();
        let out = mark_outliers_by_distance(points, distance_2d);
        let confidences: Vec<f64> = out.iter().map(|p| p.confidence).collect();
        assert_eq!(confidences, vec![1.0, 1.0, 1.0, 0.1, 0.1]);
    }

    #[test]
    fn outliers_with_fewer_than_two_distances_return_points_unchanged() {
        // Only one confident pair: the old code panicked in statistical::standard_deviation.
        let points = vec![
            det(0, 0),
            det(5, 0),
            Detection {
                inner: (9, 9),
                confidence: 0.0,
            },
        ];
        let out = mark_outliers_by_distance(points.clone(), distance_2d);
        assert_eq!(out, points);
    }

    #[test]
    fn outliers_with_no_confident_pairs_return_points_unchanged() {
        let points = vec![NOT_DETECTED, det(3, 4), NOT_DETECTED];
        let out = mark_outliers_by_distance(points.clone(), distance_2d);
        assert_eq!(out, points);
    }

    #[test]
    fn compute_2d_flat_layout() {
        let out = compute_2d(&[det(10, 0), det(10, 10), det(10, 20)]).unwrap();
        // Scale 0.1 on y; the output y is negated.
        assert_vec(&out[0].inner, (0.0, 1.0, 0.0));
        assert_vec(&out[1].inner, (0.0, 0.0, 0.0));
        assert_vec(&out[2].inner, (0.0, -1.0, 0.0));
        assert!(out.iter().all(|p| p.confident()));
    }

    #[test]
    fn compute_2d_skipped_light_keeps_its_index() {
        // Light 2 was not detected. Its position is interpolated and no light moves index.
        let raw = vec![
            det(10, 0),
            det(10, 10),
            NOT_DETECTED,
            det(10, 30),
            det(10, 40),
            det(10, 50),
        ];
        let out = compute_2d(&raw).unwrap();
        assert_eq!(out.len(), 6);
        assert_vec(&out[0].inner, (0.0, 1.0, 0.0));
        assert_vec(&out[1].inner, (0.0, 0.6, 0.0));
        assert_vec(&out[2].inner, (0.0, 0.2, 0.0));
        assert_vec(&out[3].inner, (0.0, -0.2, 0.0));
        assert_vec(&out[4].inner, (0.0, -0.6, 0.0));
        assert_vec(&out[5].inner, (0.0, -1.0, 0.0));
    }

    #[test]
    fn compute_2d_with_one_detection_is_an_error() {
        assert_eq!(
            compute_2d(&[det(3, 4), NOT_DETECTED]).map(|_| ()),
            Err(ComputeError::NotEnoughDetections {
                view: View::Front,
                found: 1
            })
        );
    }

    #[test]
    fn compute_3d_checks_lengths_before_anything_else() {
        let two = [det(1, 1), det(2, 2)];
        let one = [det(1, 1)];
        assert_eq!(
            compute_3d(&two, &two, &one, &two).map(|_| ()),
            Err(ComputeError::LengthMismatch {
                front: 2,
                right: 2,
                back: 1,
                left: 2
            })
        );
    }

    #[test]
    fn compute_3d_names_the_view_with_too_few_detections() {
        let two = [det(1, 1), det(2, 5)];
        let one = [det(1, 1), NOT_DETECTED];
        assert_eq!(
            compute_3d(&two, &two, &one, &two).map(|_| ()),
            Err(ComputeError::NotEnoughDetections {
                view: View::Back,
                found: 1
            })
        );
    }

    #[test]
    fn center_subtracts_the_offset() {
        let out = center(&[(1.0, 2.0, 3.0), (-1.0, 0.5, 0.0)], (1.0, 1.0, 1.0));
        assert_eq!(out, vec![(0.0, 1.0, 2.0), (-2.0, -0.5, -1.0)]);
    }

    #[test]
    fn compute_2d_removes_a_pixel_outlier_before_normalizing() {
        // y: 0, 1, 2, 3, 100. Distances 1, 1, 1, 97: mean 25, sample deviation 48, threshold 73.
        // The jump to 3 (distance 1) is kept, but 100 (distance 97) is marked, and so is the
        // point before it. Marking changes the scale: the confident points are 0, 1 and 2, so
        // y is normalized with span 2 (scale 1, centre 1) and then negated. The two marked
        // points are extrapolated from the confident pair before them, with confidence 0.5.
        let raw: Vec<Detection> = [0, 1, 2, 3, 100].iter().map(|&y| det(10, y)).collect();
        let out = compute_2d(&raw).unwrap();
        let expected_y = [1.0, 0.0, -1.0, -2.0, -3.0];
        let expected_confidence = [1.0, 1.0, 1.0, 0.5, 0.5];
        for (index, point) in out.iter().enumerate() {
            assert!(
                (point.inner[1] - expected_y[index]).abs() < EPS,
                "light {index}: y {} != {}",
                point.inner[1],
                expected_y[index]
            );
            assert_eq!(
                point.confidence, expected_confidence[index],
                "light {index}"
            );
        }
    }

    #[test]
    fn compute_2d_extrapolates_a_leading_gap() {
        // The placeholder at pixel y 40 is not confident. Confident y: 0, 10, 20, so the scale
        // is 0.1 and the output y is the negated normalized value. The placeholder would be at
        // -3, but it is extrapolated from the first two confident points, (0, 1) and (0, 0):
        // 1 + (1 - 0) * (1 - 0) = 2, with confidence 0.5.
        let raw = vec![
            Detection {
                inner: (10, 40),
                confidence: 0.0,
            },
            det(10, 0),
            det(10, 10),
            det(10, 20),
        ];
        let out = compute_2d(&raw).unwrap();
        assert_vec(&out[0].inner, (0.0, 2.0, 0.0));
        assert_eq!(out[0].confidence, 0.5);
        assert_vec(&out[1].inner, (0.0, 1.0, 0.0));
        assert_eq!(out[1].confidence, 1.0);
    }

    #[test]
    fn outliers_with_two_distances_can_mark_an_unconfident_neighbour() {
        // Confident points at 0, 1 and 2 give two distances, both 1: mean 1, deviation 0,
        // threshold 1. The unconfident point at 10 is 8 away from a confident neighbour, so
        // its confidence becomes 0.1. The existing math does mark it; returning the points
        // unchanged (as with fewer than two distances) would leave it at 0.0.
        // A confident point cannot be marked with exactly two distances: the threshold
        // (mean + sample deviation = max/2 + min/2 + (max - min)/sqrt(2)) is above the largest
        // distance (mean + (max - min)/2) whenever the two differ.
        let raw = vec![
            det(0, 0),
            det(1, 0),
            det(2, 0),
            Detection {
                inner: (10, 0),
                confidence: 0.0,
            },
        ];
        let out = mark_outliers_by_distance(raw.clone(), distance_2d);
        let confidences: Vec<f64> = out.iter().map(|p| p.confidence).collect();
        assert_eq!(confidences, vec![1.0, 1.0, 1.0, 0.1]);
        assert_ne!(out, raw);
        assert_eq!(out[3].inner, (10, 0));
    }

    #[test]
    fn compute_2d_rejects_a_pixel_beyond_the_maximum_even_if_unconfident() {
        // The example that used to overflow in normalize, with the placeholder as the first row.
        let raw = vec![
            Detection {
                inner: (9_223_372_036_854_775_808, 0),
                confidence: 0.0,
            },
            det(5, 1),
            det(9, 2),
        ];
        assert_eq!(
            compute_2d(&raw).map(|_| ()),
            Err(ComputeError::PixelOutOfRange {
                view: View::Front,
                light: 0,
                x: 9_223_372_036_854_775_808,
                y: 0,
            })
        );
    }

    #[test]
    fn normalize_rejects_a_confident_pixel_beyond_the_maximum() {
        let raw = vec![det(5, 1), det(MAX_PIXEL_COORDINATE + 1, 2), det(9, 2)];
        assert_eq!(
            normalize(View::Left, &raw).map(|_| ()),
            Err(ComputeError::PixelOutOfRange {
                view: View::Left,
                light: 1,
                x: MAX_PIXEL_COORDINATE + 1,
                y: 2,
            })
        );
        let raw = vec![det(5, 1), det(9, MAX_PIXEL_COORDINATE + 1)];
        assert_eq!(
            normalize(View::Right, &raw).map(|_| ()),
            Err(ComputeError::PixelOutOfRange {
                view: View::Right,
                light: 1,
                x: 9,
                y: MAX_PIXEL_COORDINATE + 1,
            })
        );
    }

    #[test]
    fn compute_3d_names_the_view_with_a_pixel_beyond_the_maximum() {
        let ok = [det(1, 1), det(2, 5)];
        let back = [
            Detection {
                inner: (MAX_PIXEL_COORDINATE + 1, 0),
                confidence: 0.0,
            },
            det(2, 5),
        ];
        assert_eq!(
            compute_3d(&ok, &ok, &back, &ok).map(|_| ()),
            Err(ComputeError::PixelOutOfRange {
                view: View::Back,
                light: 0,
                x: MAX_PIXEL_COORDINATE + 1,
                y: 0,
            })
        );
    }

    #[test]
    fn pixels_at_the_maximum_are_accepted() {
        let out = compute_2d(&[det(MAX_PIXEL_COORDINATE, 0), det(0, MAX_PIXEL_COORDINATE)]);
        assert!(out.is_ok());
    }

    #[test]
    fn compute_3d_without_any_confident_position_says_so() {
        // Lights 0 and 1 are seen from the front and back, but not from the right or left;
        // lights 2 and 3 are the other way round. No light has both an x and a z view.
        let front = [det(10, 0), det(10, 10), NOT_DETECTED, NOT_DETECTED];
        let side = [NOT_DETECTED, NOT_DETECTED, det(5, 0), det(5, 10)];
        assert_eq!(
            compute_3d(&front, &side, &front, &side).map(|_| ()),
            Err(ComputeError::NoConfidentPosition { lights: 4 })
        );
    }
}
