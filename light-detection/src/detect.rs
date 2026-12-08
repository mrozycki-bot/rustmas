//! Finding a light in a pair of pictures, one taken with the light off and one with it on. A port
//! of the configurator's OpenCV code (`cv.rs`) that gives the same numbers.

use image::{GrayImage, Rgb, RgbImage};
use imageproc::morphology::{Mask, grayscale_erode};

use crate::{Detection, PictureError, WithConfidence, encode_gray_jpeg, encode_jpeg};

/// Radius of the ring drawn by [`mark_light`], in pixels.
const MARK_RADIUS: i64 = 20;
/// The ring covers the pixels at most this far from the radius, which makes it about 2 pixels
/// thick.
const MARK_HALF_WIDTH: i64 = 1;

const CONFIDENT_COLOR: Rgb<u8> = Rgb([0, 255, 0]);
const UNCONFIDENT_COLOR: Rgb<u8> = Rgb([255, 0, 0]);

/// Names of the debug stages, in the order they are computed.
pub const DEBUG_STAGE_NAMES: [&str; 5] = [
    "1_base_grayscale",
    "2_led_grayscale",
    "3_diff",
    "4_eroded",
    "5_eroded_marked",
];

/// The picture of a debug stage.
#[derive(Debug, Clone, PartialEq)]
pub enum StagePicture {
    Gray(GrayImage),
    Color(RgbImage),
}

impl StagePicture {
    /// Encodes the picture as JPEG, see [`encode_jpeg`].
    pub fn encode_jpeg(&self) -> Result<Vec<u8>, PictureError> {
        match self {
            StagePicture::Gray(picture) => encode_gray_jpeg(picture),
            StagePicture::Color(picture) => encode_jpeg(picture),
        }
    }
}

/// An intermediate picture of a detection, for finding out why a light was or was not found.
#[derive(Debug, Clone, PartialEq)]
pub struct DebugStage {
    /// One of [`DEBUG_STAGE_NAMES`].
    pub name: &'static str,
    pub picture: StagePicture,
}

/// Converts to grayscale with the weights and rounding of OpenCV's `BGR2GRAY`. The conversion of
/// the `image` crate uses different weights.
pub fn to_grayscale(picture: &RgbImage) -> GrayImage {
    let values = picture.pixels().map(|pixel| {
        let [red, green, blue] = pixel.0.map(u32::from);
        // The weights add up to 1 << 15, so the result fits in a byte.
        ((red * 9798 + green * 19235 + blue * 3735 + (1 << 14)) >> 15) as u8
    });
    gray_picture(picture.dimensions(), values.collect())
}

/// Finds the light that is on in `on` and off in `off`: the brightest pixel of the difference of
/// the two pictures, after one erosion that removes noise. The confidence is the value of that
/// pixel divided by 255. Of several equally bright pixels the first one, row by row, wins.
pub fn detect_light(off: &GrayImage, on: &GrayImage) -> Result<Detection, PictureError> {
    let diff = absolute_difference(off, on)?;
    Ok(brightest_pixel(&erode(&diff)))
}

/// Like [`detect_light`], and also returns the intermediate pictures, in the order of
/// [`DEBUG_STAGE_NAMES`].
pub fn detect_light_with_stages(
    off: &GrayImage,
    on: &GrayImage,
) -> Result<(Detection, [DebugStage; 5]), PictureError> {
    let diff = absolute_difference(off, on)?;
    let eroded = erode(&diff);
    let detection = brightest_pixel(&eroded);

    let mut marked = RgbImage::from_fn(eroded.width(), eroded.height(), |x, y| {
        let value = eroded.get_pixel(x, y).0[0];
        Rgb([value; 3])
    });
    mark_light(&mut marked, &detection);

    let pictures = [
        StagePicture::Gray(off.clone()),
        StagePicture::Gray(on.clone()),
        StagePicture::Gray(diff),
        StagePicture::Gray(eroded),
        StagePicture::Color(marked),
    ];
    let mut names = DEBUG_STAGE_NAMES.into_iter();
    let stages = pictures.map(|picture| DebugStage {
        name: names.next().expect("as many names as pictures"),
        picture,
    });
    Ok((detection, stages))
}

/// Draws a ring around a detection: green if it is confident, otherwise red. The parts that fall
/// outside the picture are left out.
pub fn mark_light(picture: &mut RgbImage, detection: &Detection) {
    let color = if detection.confident() {
        CONFIDENT_COLOR
    } else {
        UNCONFIDENT_COLOR
    };
    let (Ok(center_x), Ok(center_y)) = (
        i64::try_from(detection.inner.0),
        i64::try_from(detection.inner.1),
    ) else {
        return;
    };

    let outer = MARK_RADIUS + MARK_HALF_WIDTH;
    let inner = MARK_RADIUS - MARK_HALF_WIDTH;
    let ring = inner * inner..=outer * outer;
    // The part of the square around the ring that is inside the picture.
    let range = |center: i64, size: u32| {
        center.saturating_sub(outer).max(0)..center.saturating_add(outer + 1).min(i64::from(size))
    };
    for y in range(center_y, picture.height()) {
        for x in range(center_x, picture.width()) {
            let distance_squared = (x - center_x).pow(2) + (y - center_y).pow(2);
            if ring.contains(&distance_squared) {
                picture.put_pixel(x as u32, y as u32, color);
            }
        }
    }
}

fn absolute_difference(off: &GrayImage, on: &GrayImage) -> Result<GrayImage, PictureError> {
    if off.dimensions() != on.dimensions() {
        return Err(PictureError::DimensionMismatch {
            off: off.dimensions(),
            on: on.dimensions(),
        });
    }
    let values = off
        .pixels()
        .zip(on.pixels())
        .map(|(off, on)| off.0[0].abs_diff(on.0[0]));
    Ok(gray_picture(off.dimensions(), values.collect()))
}

fn gray_picture((width, height): (u32, u32), values: Vec<u8>) -> GrayImage {
    GrayImage::from_raw(width, height, values).expect("one value for every pixel")
}

/// One erosion as OpenCV's `erode` does it by default: every pixel becomes the minimum of its
/// 3x3 neighbourhood, counting only the neighbours inside the picture.
fn erode(picture: &GrayImage) -> GrayImage {
    if picture.is_empty() {
        // `imageproc` panics on a picture without columns.
        return picture.clone();
    }
    grayscale_erode(picture, &Mask::square(1))
}

/// The first pixel with the highest value, row by row, as OpenCV's `minMaxLoc` finds it. A black
/// (or empty) picture gives pixel (0, 0) with confidence 0.
fn brightest_pixel(picture: &GrayImage) -> Detection {
    let values = || picture.pixels().map(|pixel| pixel.0[0]);
    let highest = values().max().unwrap_or(0);
    // An empty picture has no pixel at all, and is reported as (0, 0) too.
    let index = values().position(|value| value == highest).unwrap_or(0);
    let width = (picture.width() as usize).max(1);
    WithConfidence {
        inner: (index % width, index / width),
        confidence: f64::from(highest) / 255.0,
    }
}
