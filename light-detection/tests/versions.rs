//! Notices when the algorithms give something else than when their versions were last raised.
//! Captures remember those versions, so that they can be recalculated after a change.

use rustmas_light_detection::{
    DETECTION_VERSION, Detection, GrayImage, Luma, NOT_DETECTED, POSITIONS_VERSION, compute_2d,
    compute_3d_around_trunk, decode_picture, detect_light, to_grayscale,
};

/// Platforms differ in the last digits.
const TOLERANCE: f64 = 1e-6;
/// Of the brightness of a decoded picture, from 0 to 255. JPEG decoders may round differently.
const BRIGHTNESS_TOLERANCE: f64 = 0.5;

/// Prints the new values, to be copied here, if they aren't the expected ones.
fn check(
    (what, constant, version): (&str, &str, u32),
    actual: &[[f64; 3]],
    expected: &[[f64; 3]],
    tolerance: f64,
) {
    let same = actual.len() == expected.len()
        && actual
            .iter()
            .flatten()
            .zip(expected.iter().flatten())
            .all(|(a, b)| (a - b).abs() < tolerance);
    assert!(
        same,
        "the {what} have changed: raise {constant} (now {version}) in src/lib.rs, and store the \
         new values in this test:\n{actual:?}"
    );
}

/// A dim picture with a gradient, and round spots given as position, radius and brightness.
fn picture(spots: &[(i32, i32, i32, i32)]) -> GrayImage {
    GrayImage::from_fn(160, 120, |x, y| {
        let (x, y) = (x as i32, y as i32);
        let background = 10 + x / 16 + y / 30;
        let light: i32 = spots
            .iter()
            .map(|&(cx, cy, radius, brightness)| {
                let distance = (x - cx).pow(2) + (y - cy).pow(2);
                (brightness * (radius * radius - distance) / (radius * radius)).max(0)
            })
            .sum();
        Luma([(background + light).min(255) as u8])
    })
}

#[test]
fn the_detections_are_those_of_the_detection_version() {
    let off = picture(&[(30, 30, 6, 90)]);
    let on: [&[_]; 5] = [
        &[(30, 30, 6, 90), (100, 70, 5, 200)],
        // With a reflection.
        &[(30, 30, 6, 90), (100, 70, 5, 200), (20, 100, 4, 90)],
        // Faint.
        &[(30, 30, 6, 90), (80, 20, 5, 8)],
        // At the edge.
        &[(30, 30, 6, 90), (159, 0, 7, 150)],
        // Nothing.
        &[(30, 30, 6, 90)],
    ];
    let actual: Vec<_> = on
        .iter()
        .map(|spots| detect_light(&off, &picture(spots)).unwrap())
        .map(|d| [d.inner.0 as f64, d.inner.1 as f64, d.confidence])
        .collect();
    let version = ("detections", "DETECTION_VERSION", DETECTION_VERSION);
    check(version, &actual, DETECTIONS, TOLERANCE);

    // Decoding, with the EXIF orientation: the size and the mean brightness.
    let actual: Vec<_> = [JPEG, PNG]
        .iter()
        .map(|file| {
            let decoded = to_grayscale(&decode_picture(file).unwrap());
            let sum: f64 = decoded.pixels().map(|pixel| f64::from(pixel.0[0])).sum();
            let (width, height) = (f64::from(decoded.width()), f64::from(decoded.height()));
            [width, height, sum / (width * height)]
        })
        .collect();
    let version = ("decoded pictures", "DETECTION_VERSION", DETECTION_VERSION);
    check(version, &actual, DECODED, BRIGHTNESS_TOLERANCE);
}

/// A spiral around a cone, as four cameras see it, with a missing and a wrong detection.
fn views() -> [Vec<Detection>; 4] {
    std::array::from_fn(|view| {
        let mut detections: Vec<Detection> = (0..30)
            .map(|light| {
                let t = f64::from(light);
                let radius = 0.7 - 0.02 * t;
                let angle = 0.5 * t + view as f64 * std::f64::consts::FRAC_PI_2;
                let (across, depth) = (radius * angle.cos(), radius * angle.sin());
                let up = -0.9 + 0.06 * t;
                let scale = 400.0 * 4.0 / (4.0 + depth);
                Detection {
                    inner: (
                        (960.0 + across * scale).round() as usize,
                        (540.0 - up * scale).round() as usize,
                    ),
                    confidence: 0.9,
                }
            })
            .collect();
        detections[5 + view] = NOT_DETECTED;
        detections[17 + 2 * view].inner = (1800, 60);
        detections
    })
}

#[test]
fn the_positions_are_those_of_the_positions_version() {
    let views = views();
    let trunk = [Some((980, 900)), None, None, None];
    let tree = compute_3d_around_trunk(views.each_ref().map(|view| &view[..]), trunk).unwrap();
    let flat = compute_2d(&views[0]).unwrap();

    let actual: Vec<_> = tree
        .positions
        .iter()
        .chain(&flat)
        .map(|position| [0, 1, 2].map(|axis| position.inner[axis]))
        .collect();
    let version = ("positions", "POSITIONS_VERSION", POSITIONS_VERSION);
    check(version, &actual, POSITIONS, TOLERANCE);
}

const JPEG: &[u8] = include_bytes!("fixtures/pictures/decode/orientation6.jpg");
const PNG: &[u8] = include_bytes!("fixtures/pictures/decode/gray_alpha8.png");

#[rustfmt::skip]
const DETECTIONS: &[[f64; 3]] = &[
    [100.0, 70.0, 1.0],
    [100.0, 70.0, 0.566901408],
    [80.0, 20.0, 0.711111111],
    [159.0, 0.0, 1.0],
    [0.0, 0.0, 0.0],
];

#[rustfmt::skip]
const DECODED: &[[f64; 3]] = &[
    [15.0, 23.0, 136.034782609],
    [13.0, 11.0, 133.412587413],
];

#[rustfmt::skip]
const POSITIONS: &[[f64; 3]] = &[
    [0.748442549, -1.0, -0.077360253],
    [0.630640307, -0.93220451, 0.297791614],
    [0.352867628, -0.862249359, 0.563825397],
    [-0.005189638, -0.791827511, 0.659075675],
    [-0.354366022, -0.720547168, 0.571887835],
    [-0.609194636, -0.650667213, 0.334890732],
    [-0.715370744, -0.581708412, 0.018327433],
    [-0.658885761, -0.511617106, -0.300135843],
    [-0.460877728, -0.441633571, -0.54299557],
    [-0.182764406, -0.374364093, -0.659075675],
    [0.104975244, -0.305683384, -0.626617071],
    [0.332466107, -0.238160197, -0.466038472],
    [0.450182819, -0.169574125, -0.224647236],
    [0.436505197, -0.100468285, 0.030875497],
    [0.305698267, -0.031089351, 0.24005291],
    [0.101936071, 0.037683392, 0.353631586],
    [-0.120236966, 0.106519777, 0.353738799],
    [-0.304890931, 0.176531839, 0.253452204],
    [-0.412127944, 0.245034748, 0.084156134],
    [-0.422021827, 0.313086887, -0.104735438],
    [-0.345415664, 0.38100306, -0.263239126],
    [-0.209730911, 0.448781447, -0.358206659],
    [-0.056852903, 0.518864626, -0.374472787],
    [0.075888402, 0.587684151, -0.318548535],
    [0.156332875, 0.656796807, -0.212694838],
    [0.172398925, 0.725926328, -0.092640733],
    [0.13080656, 0.794231025, 0.010310406],
    [0.051998, 0.863003644, 0.070580484],
    [-0.035307527, 0.932334603, 0.082116915],
    [-0.106720108, 1.0, 0.050578956],
    [0.736535662, -1.001455604, 0.0],
    [0.564774381, -0.858806405, 0.0],
    [0.285298399, -0.751091703, 0.0],
    [-0.03202329, -0.675400291, 0.0],
    [-0.340611354, -0.625909753, 0.0],
    [-0.537117904, -0.598253275, 0.0],
    [-0.733624454, -0.570596798, 0.0],
    [-0.721979622, -0.541484716, 0.0],
    [-0.5356623, -0.497816594, 0.0],
    [-0.224163028, -0.433770015, 0.0],
    [0.107714702, -0.349344978, 0.0],
    [0.355167394, -0.259097525, 0.0],
    [0.454148472, -0.168850073, 0.0],
    [0.410480349, -0.090247453, 0.0],
    [0.264919942, -0.017467249, 0.0],
    [0.069868996, 0.04657933, 0.0],
    [-0.060407569, 0.117176128, 0.0],
    [-0.190684134, 0.187772926, 0.0],
    [-0.320960699, 0.258369723, 0.0],
    [-0.451237263, 0.328966521, 0.0],
    [-0.384279476, 0.410480349, 0.0],
    [-0.244541485, 0.491994178, 0.0],
    [-0.07860262, 0.570596798, 0.0],
    [0.064046579, 0.637554585, 0.0],
    [0.145560408, 0.695778748, 0.0],
    [0.154294032, 0.748180495, 0.0],
    [0.107714702, 0.800582242, 0.0],
    [0.029112082, 0.858806405, 0.0],
    [-0.058224163, 0.925764192, 0.0],
    [-0.128093159, 0.998544396, 0.0],
];
