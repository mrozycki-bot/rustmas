//! Finding a light in a pair of pictures, one taken with the light off and one with it on.
//!
//! The light is the brightest spot of what got brighter. How bright it is says little about whether
//! it is the light: a light behind branches is dim, and a reflection or somebody walking by is
//! bright. What tells is whether another spot is nearly as bright, so that is the confidence.

use image::{GrayImage, Rgb, RgbImage};

use crate::{Detection, NOT_DETECTED, PictureError, WithConfidence, encode_gray_jpeg, encode_jpeg};

/// Radius of the ring drawn by [`mark_light`], in pixels.
const MARK_RADIUS: i64 = 20;
/// The ring covers the pixels at most this far from the radius, which makes it about 2 pixels
/// thick.
const MARK_HALF_WIDTH: i64 = 1;

/// The second brightest spot is looked for further from the brightest than this part of the longer
/// side of the picture (60 pixels of 1920), as the glow of the light surrounds it.
const GLOW_PART: usize = 32;
/// The same in pixels, for tiny pictures.
const MIN_GLOW: usize = 10;
/// A spot which got brighter by less than this, of 255, can be noise, and is less credible the
/// dimmer it is. The dimmest spots in a real capture were three times as bright.
const FAINT: f64 = 10.0;

const CONFIDENT_COLOR: Rgb<u8> = Rgb([0, 255, 0]);
const UNCONFIDENT_COLOR: Rgb<u8> = Rgb([255, 0, 0]);

/// Names of the debug stages, in the order they are computed.
pub const DEBUG_STAGE_NAMES: [&str; 5] = [
    "1_base_grayscale",
    "2_led_grayscale",
    "3_diff",
    "4_blurred",
    "5_blurred_marked",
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

/// Finds the light that is on in `on` and off in `off`: the brightest pixel of what got brighter,
/// averaged over 3x3 pixels against noise. Of several equally bright pixels the first one, row by
/// row, wins.
///
/// The confidence is 1 if nothing else got brighter, and 0 if another spot, away from the glow of
/// the first one, got as bright. A spot half as bright gives 0.5.
pub fn detect_light(off: &GrayImage, on: &GrayImage) -> Result<Detection, PictureError> {
    Ok(brightest_spot(&Blurred::new(&increase(off, on)?)))
}

/// Like [`detect_light`], and also returns the intermediate pictures, in the order of
/// [`DEBUG_STAGE_NAMES`].
pub fn detect_light_with_stages(
    off: &GrayImage,
    on: &GrayImage,
) -> Result<(Detection, [DebugStage; 5]), PictureError> {
    let diff = increase(off, on)?;
    let blurred = Blurred::new(&diff);
    let detection = brightest_spot(&blurred);
    let blurred = blurred.to_picture();

    let mut marked = RgbImage::from_fn(blurred.width(), blurred.height(), |x, y| {
        let value = blurred.get_pixel(x, y).0[0];
        Rgb([value; 3])
    });
    mark_light(&mut marked, &detection);

    let pictures = [
        StagePicture::Gray(off.clone()),
        StagePicture::Gray(on.clone()),
        StagePicture::Gray(diff),
        StagePicture::Gray(blurred),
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

/// How much brighter every pixel is with the light on. Those which got darker count as unchanged.
fn increase(off: &GrayImage, on: &GrayImage) -> Result<GrayImage, PictureError> {
    if off.dimensions() != on.dimensions() {
        return Err(PictureError::DimensionMismatch {
            off: off.dimensions(),
            on: on.dimensions(),
        });
    }
    let values = off
        .pixels()
        .zip(on.pixels())
        .map(|(off, on)| on.0[0].saturating_sub(off.0[0]));
    Ok(gray_picture(off.dimensions(), values.collect()))
}

fn gray_picture((width, height): (u32, u32), values: Vec<u8>) -> GrayImage {
    GrayImage::from_raw(width, height, values).expect("one value for every pixel")
}

/// A picture in which every pixel is the mean of its 3x3 neighbourhood, counting only the
/// neighbours inside the picture.
struct Blurred {
    width: usize,
    height: usize,
    /// In units of 1/[`Blurred::SCALE`], in which the mean of 1 to 9 neighbours is exact.
    values: Vec<u16>,
}

impl Blurred {
    /// Divisible by every possible number of neighbours: 1, 2, 3, 4, 6 and 9.
    const SCALE: u16 = 36;

    fn new(picture: &GrayImage) -> Self {
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let pixels = picture.as_raw();
        let mut values = Vec::with_capacity(width * height);
        let mut columns = vec![0u16; width];
        for y in 0..height {
            let rows = y.saturating_sub(1)..(y + 2).min(height);
            columns.fill(0);
            for row in rows.clone() {
                for (sum, &value) in columns.iter_mut().zip(&pixels[row * width..]) {
                    *sum += u16::from(value);
                }
            }
            values.extend((0..width).map(|x| {
                let neighbours = &columns[x.saturating_sub(1)..(x + 2).min(width)];
                let count = (neighbours.len() * rows.len()) as u16;
                neighbours.iter().sum::<u16>() * (Self::SCALE / count)
            }));
        }
        Self {
            width,
            height,
            values,
        }
    }

    fn to_picture(&self) -> GrayImage {
        let round = |value: &u16| ((value + Self::SCALE / 2) / Self::SCALE) as u8;
        let values = self.values.iter().map(round).collect();
        gray_picture((self.width as u32, self.height as u32), values)
    }
}

/// The first pixel with the highest value, row by row, with the confidence that it is the light. A
/// black (or empty) picture gives pixel (0, 0) with confidence 0.
fn brightest_spot(picture: &Blurred) -> Detection {
    let highest = picture.values.iter().copied().max().unwrap_or(0);
    if highest == 0 {
        return NOT_DETECTED;
    }
    let index = picture.values.iter().position(|&value| value == highest);
    let index = index.expect("the highest value is there");
    let (x, y) = (index % picture.width, index / picture.width);

    let glow = (picture.width.max(picture.height) / GLOW_PART).max(MIN_GLOW);
    let left = x.saturating_sub(glow);
    let right = (x + glow + 1).min(picture.width);
    let second = picture
        .values
        .chunks_exact(picture.width)
        .enumerate()
        .flat_map(|(row, values)| {
            if row.abs_diff(y) <= glow {
                [&values[..left], &values[right..]]
            } else {
                [values, &[]]
            }
        })
        .flatten()
        .copied()
        .max()
        .unwrap_or(0);

    let levels = f64::from(highest) / f64::from(Blurred::SCALE);
    WithConfidence {
        inner: (x, y),
        confidence: (1.0 - f64::from(second) / f64::from(highest)) * (levels / FAINT).min(1.0),
    }
}
