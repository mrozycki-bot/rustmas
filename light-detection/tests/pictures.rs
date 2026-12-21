//! The picture side. Decoding and grayscale are compared with OpenCV: these fixtures and what they
//! expect come from cv2, see `tests/fixtures/generate_pictures.py`. Finding the light is no longer
//! what the old configurator did, and has tests of its own.

use std::{fs, path::PathBuf};

use rustmas_light_detection::{
    DEBUG_STAGE_NAMES, Detection, GrayImage, Luma, MAX_PICTURE_SIDE, PictureError, PictureFormat,
    Rgb, RgbImage, StagePicture, WithConfidence, decode_picture, detect_format, detect_light,
    detect_light_with_stages, encode_gray_jpeg, encode_jpeg, mark_light, to_grayscale,
};

const LOSSLESS_DETECTION_CASES: usize = 34;
const LOSSLESS_DECODING_CASES: usize = 27;
const JPEG_DECODING_CASES: usize = 16;

/// Largest difference allowed between this decoder and OpenCV's (libjpeg) in any channel of a
/// decoded JPEG. The fixtures differ by at most 3.
const JPEG_TOLERANCE: u8 = 4;

const GREEN: Rgb<u8> = Rgb([0, 255, 0]);
const RED: Rgb<u8> = Rgb([255, 0, 0]);

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pictures")
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(fixtures().join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The file names in a fixture directory, without the expected results.
fn inputs(directory: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(fixtures().join(directory))
        .expect("fixture directory")
        .map(|entry| entry.expect("directory entry").file_name())
        .map(|name| name.into_string().expect("unicode file name"))
        .filter(|name| !name.ends_with("_expected.png"))
        .collect();
    names.sort();
    names
}

fn decode_fixture(name: &str) -> RgbImage {
    decode_picture(&fixture(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// An expected picture, read by the `image` crate directly: these are plain 8-bit PNG files
/// written by cv2.
fn expected_rgb(name: &str) -> RgbImage {
    image::load_from_memory(&fixture(name))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .into_rgb8()
}

/// The grayscale pictures cv2 computed for a detection case, off and on. The file also has the
/// difference and its erosion, which the old configurator looked for the light in.
fn expected_gray(case: &str) -> [GrayImage; 2] {
    let name = format!("detection/{case}_expected.png");
    let stacked = image::load_from_memory(&fixture(&name))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .into_luma8();
    let (width, height) = (stacked.width(), stacked.height() / 4);
    let length = (width * height) as usize;
    [0, 1].map(|i| {
        let pixels = stacked.as_raw()[i * length..(i + 1) * length].to_vec();
        GrayImage::from_raw(width, height, pixels).expect("stage size")
    })
}

/// Where the old configurator found the light.
struct Maximum {
    case: String,
    position: (usize, usize),
}

fn maxima() -> Vec<Maximum> {
    String::from_utf8(fixture("detection/maxima.txt"))
        .expect("text")
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            Maximum {
                case: fields[0].to_owned(),
                position: (fields[1].parse().unwrap(), fields[2].parse().unwrap()),
            }
        })
        .collect()
}

fn largest_difference(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

fn gray_pair(case: &str, extension: &str) -> (GrayImage, GrayImage) {
    let gray = |side: &str| {
        to_grayscale(&decode_fixture(&format!(
            "detection/{case}_{side}.{extension}"
        )))
    };
    (gray("off"), gray("on"))
}

fn stage_gray(picture: &StagePicture) -> &GrayImage {
    match picture {
        StagePicture::Gray(picture) => picture,
        StagePicture::Color(_) => panic!("expected a gray stage"),
    }
}

#[test]
fn grayscale_of_lossless_pictures_matches_opencv_exactly() {
    let mut cases = 0;
    for Maximum { case, .. } in maxima() {
        if case.starts_with("jpeg_") {
            continue;
        }
        let (off, on) = gray_pair(&case, "png");
        assert_eq!([off, on], expected_gray(&case), "{case}");
        cases += 1;
    }
    assert_eq!(cases, LOSSLESS_DETECTION_CASES);
}

#[test]
fn a_light_in_a_noisy_scene_is_found_where_opencv_found_it() {
    let mut cases = 0;
    for Maximum { case, position } in maxima() {
        let extension = match case.as_str() {
            "scene" => "png",
            "jpeg_scene" | "jpeg_scene_odd" => "jpg",
            _ => continue,
        };
        let (off, on) = gray_pair(&case, extension);
        for (got, want) in [&off, &on].into_iter().zip(&expected_gray(&case)) {
            assert_eq!(got.dimensions(), want.dimensions(), "{case}");
            let difference = largest_difference(got.as_raw(), want.as_raw());
            assert!(difference <= JPEG_TOLERANCE, "{case}: {difference}");
        }
        let detection = detect_light(&off, &on).unwrap();
        assert!(
            detection.inner.0.abs_diff(position.0) <= 1
                && detection.inner.1.abs_diff(position.1) <= 1,
            "{case}: found {:?}, OpenCV found {position:?}",
            detection.inner
        );
        assert!(detection.confidence > 0.8, "{case}: {detection:?}");
        cases += 1;
    }
    assert_eq!(cases, 3);
}

/// A dark picture with bright 5x5 spots around the given centers.
fn spots(spots: &[(u32, u32, u8)]) -> GrayImage {
    let mut picture = GrayImage::from_pixel(200, 100, Luma([20]));
    for &(x, y, value) in spots {
        for dx in 0..5 {
            for dy in 0..5 {
                picture.put_pixel(x + dx - 2, y + dy - 2, Luma([20 + value]));
            }
        }
    }
    picture
}

#[test]
fn confidence_tells_how_much_brighter_the_light_is_than_anything_else() {
    let find = |on: &[(u32, u32, u8)]| detect_light(&spots(&[]), &spots(on)).unwrap();
    // The first of the equally bright pixels, one from the corner of the spot.
    assert_eq!(find(&[(50, 40, 200)]), detection_at(49, 39, 1.0));
    // A dim light is as good if there is nothing else.
    assert_eq!(find(&[(50, 40, 40)]), detection_at(49, 39, 1.0));
    assert_eq!(find(&[(50, 40, 200), (150, 60, 50)]).confidence, 0.75);
    assert_eq!(find(&[(50, 40, 200), (52, 80, 100)]).confidence, 0.5);
    assert_eq!(find(&[(50, 40, 200), (150, 40, 200)]).confidence, 0.0);
    // Next to the light is its glow.
    assert_eq!(find(&[(50, 40, 200), (56, 40, 150)]).confidence, 1.0);
    // Too faint to be told from noise.
    assert_eq!(find(&[(50, 40, 2)]).confidence, 0.2);
}

#[test]
fn what_got_darker_is_not_a_light() {
    let off = spots(&[(150, 60, 220)]);
    let on = spots(&[(50, 40, 60)]);
    assert_eq!(detect_light(&off, &on).unwrap(), detection_at(49, 39, 1.0));
}

#[test]
fn noise_is_not_a_light() {
    for case in ["noise", "noise_wide", "noise_dim"] {
        let (off, on) = gray_pair(case, "png");
        let detection = detect_light(&off, &on).unwrap();
        assert!(!detection.confident(), "{case}: {detection:?}");
    }
}

#[test]
fn lights_at_the_border_and_in_tiny_pictures_are_found() {
    for case in [
        "corner_top_left",
        "corner_bottom_right",
        "border_left",
        "border_top",
    ] {
        let (off, on) = gray_pair(case, "png");
        let detection = detect_light(&off, &on).unwrap();
        let (x, y) = detection.inner;
        assert!(detection.confident(), "{case}");
        assert!(on.get_pixel(x as u32, y as u32).0[0] >= 210, "{case}");
    }
    for (width, height) in [(1, 1), (1, 2), (2, 1), (1, 17), (17, 1), (2, 2), (3, 3)] {
        let (off, on) = gray_pair(&format!("size_{width}x{height}"), "png");
        let (x, y) = detect_light(&off, &on).unwrap().inner;
        assert!(x < width && y < height);
    }
}

#[test]
fn all_black_difference_is_found_nowhere() {
    let black = GrayImage::new(8, 6);
    let detection = detect_light(&black, &black).unwrap();
    assert_eq!(detection.inner, (0, 0));
    assert_eq!(detection.confidence, 0.0);
}

#[test]
fn empty_pictures_do_not_panic() {
    for (width, height) in [(0, 0), (0, 5), (5, 0)] {
        let empty = GrayImage::new(width, height);
        let (detection, stages) = detect_light_with_stages(&empty, &empty).unwrap();
        assert_eq!(detection.inner, (0, 0));
        assert_eq!(detection.confidence, 0.0);
        assert!(matches!(
            stages[4].picture.encode_jpeg(),
            Err(PictureError::Encode(_))
        ));
    }
}

#[test]
fn pictures_of_different_sizes_are_rejected() {
    let off = GrayImage::new(3, 2);
    for on in [
        GrayImage::new(2, 3),
        GrayImage::new(3, 3),
        GrayImage::new(4, 2),
    ] {
        let expected = PictureError::DimensionMismatch {
            off: (3, 2),
            on: on.dimensions(),
        };
        assert_eq!(detect_light(&off, &on), Err(expected.clone()));
        assert_eq!(detect_light_with_stages(&off, &on).unwrap_err(), expected);
    }
}

#[test]
fn debug_stages_have_fixed_names_and_can_be_saved() {
    let (off, on) = gray_pair("scene", "png");
    let (detection, stages) = detect_light_with_stages(&off, &on).unwrap();
    let names: Vec<&str> = stages.iter().map(|stage| stage.name).collect();
    assert_eq!(names, DEBUG_STAGE_NAMES);
    assert_eq!(
        names,
        [
            "1_base_grayscale",
            "2_led_grayscale",
            "3_diff",
            "4_blurred",
            "5_blurred_marked"
        ]
    );

    // The last stage is the blurred difference in colour, with the detection marked.
    let blurred = stage_gray(&stages[3].picture);
    let mut expected = RgbImage::from_fn(blurred.width(), blurred.height(), |x, y| {
        Rgb([blurred.get_pixel(x, y).0[0]; 3])
    });
    mark_light(&mut expected, &detection);
    assert_eq!(stages[4].picture, StagePicture::Color(expected));

    for stage in &stages {
        let jpeg = stage.picture.encode_jpeg().unwrap();
        assert_eq!(detect_format(&jpeg), Ok(PictureFormat::Jpeg));
        assert_eq!(
            decode_picture(&jpeg).unwrap().dimensions(),
            off.dimensions()
        );
    }
}

#[test]
fn decoding_lossless_pictures_matches_opencv_exactly() {
    let mut cases = 0;
    for name in inputs("decode") {
        let Some(stem) = name.strip_suffix(".png") else {
            continue;
        };
        let got = decode_fixture(&format!("decode/{name}"));
        let want = expected_rgb(&format!("decode/{stem}_png_expected.png"));
        assert_eq!(got.dimensions(), want.dimensions(), "{name}");
        assert_eq!(got, want, "{name}");
        cases += 1;
    }
    assert_eq!(cases, LOSSLESS_DECODING_CASES);
}

#[test]
fn decoding_jpeg_pictures_is_close_to_opencv() {
    let mut cases = 0;
    let mut worst = 0;
    for name in inputs("decode") {
        let Some(stem) = name.strip_suffix(".jpg") else {
            continue;
        };
        let got = decode_fixture(&format!("decode/{name}"));
        let want = expected_rgb(&format!("decode/{stem}_jpg_expected.png"));
        assert_eq!(got.dimensions(), want.dimensions(), "{name}");
        let difference = largest_difference(got.as_raw(), want.as_raw());
        println!("{name}: differs from OpenCV by at most {difference}");
        assert!(difference <= JPEG_TOLERANCE, "{name}: {difference}");
        worst = worst.max(difference);
        cases += 1;
    }
    println!("largest difference: {worst}");
    assert_eq!(cases, JPEG_DECODING_CASES);
}

#[test]
fn all_eight_orientations_are_distinct_and_swap_sides() {
    // The exact pixels are compared with OpenCV by the decoding tests. This makes sure that
    // the fixtures can tell the orientations apart.
    let pictures: Vec<RgbImage> = (1..=8)
        .map(|n| decode_fixture(&format!("decode/orientation{n}.png")))
        .collect();
    for (i, picture) in pictures.iter().enumerate() {
        let expected_size = if i < 4 { (23, 15) } else { (15, 23) };
        assert_eq!(picture.dimensions(), expected_size, "orientation {}", i + 1);
        for other in &pictures[i + 1..] {
            assert_ne!(picture, other);
        }
    }
}

#[test]
fn format_is_told_by_content() {
    assert_eq!(
        detect_format(&fixture("decode/rgb8.png")),
        Ok(PictureFormat::Png)
    );
    assert_eq!(
        detect_format(&fixture("decode/jpeg_420.jpg")),
        Ok(PictureFormat::Jpeg)
    );
    assert_eq!(PictureFormat::Png.extension(), "png");
    assert_eq!(PictureFormat::Jpeg.extension(), "jpg");
    assert_eq!(PictureFormat::Png.mime_type(), "image/png");
    assert_eq!(PictureFormat::Jpeg.mime_type(), "image/jpeg");
}

#[test]
fn other_formats_are_unsupported() {
    let noise: Vec<u8> = (0..4000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let inputs: [&[u8]; 10] = [
        b"",
        b"\xff",
        b"\xff\xd8",
        b"\x89PNG",
        b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff",
        b"BM\x3a\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00\x28\x00\x00\x00",
        b"II*\x00\x08\x00\x00\x00\x00\x00",
        b"RIFF\x1a\x00\x00\x00WEBPVP8L",
        b"just some text",
        &noise,
    ];
    for input in inputs {
        assert_eq!(
            decode_picture(input),
            Err(PictureError::UnsupportedFormat),
            "{:?}",
            &input[..input.len().min(8)]
        );
        assert_eq!(detect_format(input), Err(PictureError::UnsupportedFormat));
    }
}

fn assert_undecodable(bytes: &[u8], format: PictureFormat, context: &str) {
    match decode_picture(bytes) {
        Err(PictureError::Undecodable { format: got, .. }) => assert_eq!(got, format, "{context}"),
        other => panic!(
            "{context}: expected an undecodable {format}, got {:?}",
            other.map(|picture| picture.dimensions())
        ),
    }
}

#[test]
fn every_truncated_jpeg_is_undecodable() {
    for name in [
        "decode/jpeg_420.jpg",
        "decode/jpeg_progressive.jpg",
        "decode/jpeg_restart.jpg",
        "decode/orientation6.jpg",
    ] {
        let bytes = fixture(name);
        for length in 3..bytes.len() {
            assert_undecodable(
                &bytes[..length],
                PictureFormat::Jpeg,
                &format!("{name} cut to {length} bytes"),
            );
        }
    }
}

#[test]
fn every_truncated_png_is_undecodable() {
    // The one exception: a file that lacks only (part of) the checksum of its empty end chunk
    // has all of its pixels, and is accepted although OpenCV refuses it.
    const END_CHECKSUM: usize = 4;
    for name in ["decode/rgb8.png", "decode/interlaced.png"] {
        let bytes = fixture(name);
        for length in 8..bytes.len() - END_CHECKSUM {
            assert_undecodable(
                &bytes[..length],
                PictureFormat::Png,
                &format!("{name} cut to {length} bytes"),
            );
        }
        for length in bytes.len() - END_CHECKSUM..bytes.len() {
            assert_eq!(
                decode_picture(&bytes[..length]),
                decode_picture(&bytes),
                "{name} cut to {length} bytes"
            );
        }
    }
}

#[test]
fn damaged_pictures_are_undecodable() {
    assert_undecodable(
        &fixture("invalid/missing_rows.png"),
        PictureFormat::Png,
        "missing rows",
    );
    let mut corrupt = fixture("decode/rgb8.png");
    let middle = corrupt.len() / 2;
    corrupt[middle] ^= 0x55;
    assert_undecodable(&corrupt, PictureFormat::Png, "flipped bits");
    assert_undecodable(b"\xff\xd8\xff\xd9", PictureFormat::Jpeg, "empty JPEG");
    assert_undecodable(
        b"\xff\xd8\xffgarbage\xff\xd9",
        PictureFormat::Jpeg,
        "garbage JPEG",
    );
    assert_undecodable(
        b"\x89PNG\r\n\x1a\ngarbage",
        PictureFormat::Png,
        "garbage PNG",
    );
}

#[test]
fn data_after_the_end_of_a_jpeg_is_ignored() {
    let mut bytes = fixture("decode/jpeg_420.jpg");
    let picture = decode_picture(&bytes).unwrap();
    bytes.extend_from_slice(b"\0\0trailing data\xff");
    assert_eq!(decode_picture(&bytes).unwrap(), picture);
}

#[test]
fn pictures_up_to_the_size_limit_are_accepted() {
    for extension in ["png", "jpg"] {
        for (width, height) in [(MAX_PICTURE_SIDE, 1), (1, MAX_PICTURE_SIDE)] {
            let name = format!("limit/{width}x{height}.{extension}");
            assert_eq!(decode_fixture(&name).dimensions(), (width, height));
        }
    }
}

#[test]
fn oversize_pictures_are_rejected() {
    let sizes = [
        ("4097x1.png", (4097, 1)),
        ("1x4097.png", (1, 4097)),
        ("4097x1.jpg", (4097, 1)),
        ("1x4097.jpg", (1, 4097)),
        // These two have only a header, which is enough to refuse them.
        ("100000x100000.png", (100_000, 100_000)),
        ("65535x65535.jpg", (65535, 65535)),
    ];
    for (name, (width, height)) in sizes {
        assert_eq!(
            decode_picture(&fixture(&format!("invalid/too_large_{name}"))),
            Err(PictureError::TooLarge { width, height }),
            "{name}"
        );
    }
    // A header claiming the largest size a PNG can express.
    let mut huge = fixture("invalid/too_large_100000x100000.png");
    huge[16..24].fill(0xff);
    assert_eq!(
        decode_picture(&huge),
        Err(PictureError::TooLarge {
            width: u32::MAX,
            height: u32::MAX
        })
    );
}

fn detection_at(x: usize, y: usize, confidence: f64) -> Detection {
    WithConfidence {
        inner: (x, y),
        confidence,
    }
}

fn colored_pixels(picture: &RgbImage) -> Vec<(i64, i64)> {
    picture
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0 != [0, 0, 0])
        .map(|(x, y, _)| (i64::from(x), i64::from(y)))
        .collect()
}

#[test]
fn confident_detections_are_marked_green_and_others_red() {
    for (confidence, color) in [
        (1.0, GREEN),
        (0.31, GREEN),
        (77.0 / 255.0, GREEN),
        (76.0 / 255.0, RED),
        (0.3, RED),
        (0.0, RED),
    ] {
        let mut picture = RgbImage::new(64, 64);
        mark_light(&mut picture, &detection_at(32, 32, confidence));
        let pixels = colored_pixels(&picture);
        assert!(!pixels.is_empty());
        for (x, y) in pixels {
            assert_eq!(
                *picture.get_pixel(x as u32, y as u32),
                color,
                "confidence {confidence}"
            );
        }
    }
}

#[test]
fn the_mark_is_a_ring_of_radius_20() {
    let (center_x, center_y) = (40, 30);
    let mut picture = RgbImage::new(80, 70);
    mark_light(&mut picture, &detection_at(center_x, center_y, 1.0));
    let (cx, cy) = (center_x as i64, center_y as i64);

    let colored = colored_pixels(&picture);
    for &(x, y) in &colored {
        let distance = ((x - cx) as f64).hypot((y - cy) as f64);
        assert!(
            (19.0..=21.0).contains(&distance),
            "({x}, {y}) is {distance} away"
        );
    }
    // Closed all the way round.
    for degree in 0..360 {
        let angle = f64::from(degree).to_radians();
        let x = (cx as f64 + 20.0 * angle.cos()).round() as u32;
        let y = (cy as f64 + 20.0 * angle.sin()).round() as u32;
        assert_eq!(*picture.get_pixel(x, y), GREEN, "gap at {degree} degrees");
    }
    for (offset, marked) in [(18, false), (19, true), (20, true), (21, true), (22, false)] {
        for (dx, dy) in [(offset, 0), (-offset, 0), (0, offset), (0, -offset)] {
            let pixel = picture.get_pixel((cx + dx) as u32, (cy + dy) as u32);
            assert_eq!(*pixel == GREEN, marked, "offset ({dx}, {dy})");
        }
    }
    assert_eq!(*picture.get_pixel(40, 30), Rgb([0, 0, 0]));
}

#[test]
fn the_ring_lies_within_the_one_opencv_draws() {
    // The pixels OpenCV's anti-aliased circle (radius 20, thickness 2) covers completely.
    let opencv = image::load_from_memory(&fixture("ring.png"))
        .unwrap()
        .into_luma8();
    let mut picture = RgbImage::new(64, 64);
    mark_light(&mut picture, &detection_at(32, 32, 1.0));
    let colored = colored_pixels(&picture);
    assert!(colored.len() > 200);
    for (x, y) in colored {
        assert_eq!(opencv.get_pixel(x as u32, y as u32).0, [255], "({x}, {y})");
    }
}

#[test]
fn marks_are_clipped_at_the_borders() {
    let mut full = RgbImage::new(100, 100);
    mark_light(&mut full, &detection_at(50, 50, 1.0));

    // A ring centred near or outside a border is the matching part of a whole ring.
    for (x, y) in [
        (0, 0),
        (29, 0),
        (0, 19),
        (29, 19),
        (15, 10),
        (30, 20),
        (45, 10),
        (10, 40),
        (49, 39),
        (200, 200),
    ] {
        let mut small = RgbImage::new(30, 20);
        mark_light(&mut small, &detection_at(x, y, 1.0));
        for (px, py, pixel) in small.enumerate_pixels() {
            let (fx, fy) = (i64::from(px) - x as i64 + 50, i64::from(py) - y as i64 + 50);
            let expected = if (0..100).contains(&fx) && (0..100).contains(&fy) {
                *full.get_pixel(fx as u32, fy as u32)
            } else {
                Rgb([0, 0, 0])
            };
            assert_eq!(*pixel, expected, "centre ({x}, {y}), pixel ({px}, {py})");
        }
    }
}

#[test]
fn marking_far_outside_or_tiny_pictures_does_not_panic() {
    for (x, y) in [
        (usize::MAX, 0),
        (0, usize::MAX),
        (usize::MAX, usize::MAX),
        (i64::MAX as usize, i64::MAX as usize),
        (u32::MAX as usize, 5),
    ] {
        let mut picture = RgbImage::new(10, 10);
        mark_light(&mut picture, &detection_at(x, y, 1.0));
        assert!(colored_pixels(&picture).is_empty(), "centre ({x}, {y})");
    }
    for (width, height) in [(0, 0), (1, 1), (0, 7), (7, 0)] {
        mark_light(&mut RgbImage::new(width, height), &detection_at(0, 0, 0.0));
    }
}

/// The first quantization table of a JPEG, which is set by the quality.
fn first_quantization_table(jpeg: &[u8]) -> &[u8] {
    let marker = jpeg
        .windows(2)
        .position(|pair| pair == [0xff, 0xdb])
        .expect("a quantization table");
    // Marker (2), length (2), precision and number (1), 64 values.
    &jpeg[marker + 5..marker + 69]
}

#[test]
fn jpeg_is_written_with_the_quality_opencv_uses() {
    // Written by cv2.imencode with quality 95, the default of imwrite.
    let opencv = fixture("decode/jpeg_420.jpg");
    let picture = decode_picture(&opencv).unwrap();
    let ours = encode_jpeg(&picture).unwrap();
    assert_eq!(
        first_quantization_table(&ours),
        first_quantization_table(&opencv)
    );
    let gray = encode_gray_jpeg(&to_grayscale(&picture)).unwrap();
    assert_eq!(
        first_quantization_table(&gray),
        first_quantization_table(&opencv)
    );
}

#[test]
fn encoded_pictures_decode_close_to_the_original() {
    let smooth = RgbImage::from_fn(61, 43, |x, y| Rgb([200, (x * 3) as u8, (y * 4) as u8]));
    let decoded = decode_picture(&encode_jpeg(&smooth).unwrap()).unwrap();
    assert_eq!(decoded.dimensions(), smooth.dimensions());
    let difference = largest_difference(decoded.as_raw(), smooth.as_raw());
    assert!(difference <= 6, "colour differs by {difference}");

    let gray = to_grayscale(&smooth);
    let decoded = decode_picture(&encode_gray_jpeg(&gray).unwrap()).unwrap();
    assert_eq!(decoded.dimensions(), gray.dimensions());
    for (x, y, pixel) in decoded.enumerate_pixels() {
        let [r, g, b] = pixel.0;
        assert!(r == g && g == b);
        assert!(r.abs_diff(gray.get_pixel(x, y).0[0]) <= 3);
    }
}

#[test]
fn empty_pictures_cannot_be_encoded() {
    assert!(matches!(
        encode_jpeg(&RgbImage::new(0, 3)),
        Err(PictureError::Encode(_))
    ));
    assert!(matches!(
        encode_gray_jpeg(&GrayImage::new(3, 0)),
        Err(PictureError::Encode(_))
    ));
}
