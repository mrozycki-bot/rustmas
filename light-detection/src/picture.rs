//! Reading and writing pictures: JPEG and PNG in, JPEG out.
//!
//! [`decode_picture`] gives the pixels that `cv2.imread(path, 1)` gives (in RGB order), which is
//! what the old configurator worked on.

use std::{fmt, io::Cursor};

use image::{
    DynamicImage, ExtendedColorType, GrayImage, ImageDecoder, ImageError, Limits, RgbImage,
    codecs::{
        jpeg::{JpegDecoder, JpegEncoder},
        png::PngDecoder,
    },
    metadata::Orientation,
};

/// Largest accepted width and height of a picture, in pixels.
pub const MAX_PICTURE_SIDE: u32 = 4096;

/// The JPEG quality of encoded pictures, the default of OpenCV's `imwrite`.
const JPEG_QUALITY: u8 = 95;

/// Memory the PNG decoder may use for each of its internal buffers.
const MAX_PNG_ALLOCATION: u64 = 256 * 1024 * 1024;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG_SIGNATURE: &[u8] = b"\xff\xd8\xff";

/// A picture format accepted by [`decode_picture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureFormat {
    Jpeg,
    Png,
}

impl PictureFormat {
    /// The file name extension, without a dot.
    pub fn extension(self) -> &'static str {
        match self {
            PictureFormat::Jpeg => "jpg",
            PictureFormat::Png => "png",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            PictureFormat::Jpeg => "image/jpeg",
            PictureFormat::Png => "image/png",
        }
    }
}

impl fmt::Display for PictureFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            PictureFormat::Jpeg => "JPEG",
            PictureFormat::Png => "PNG",
        };
        f.write_str(name)
    }
}

/// Errors from working with pictures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PictureError {
    /// The data does not start like a JPEG or a PNG.
    #[error("unsupported picture format: only JPEG and PNG are accepted")]
    UnsupportedFormat,

    /// A side is longer than [`MAX_PICTURE_SIDE`].
    #[error(
        "picture is too large: {width}x{height}, at most {MAX_PICTURE_SIDE} pixels per side are accepted"
    )]
    TooLarge { width: u32, height: u32 },

    /// The data is a JPEG or a PNG, but it is damaged, incomplete or uses an unsupported feature.
    #[error("cannot decode the {format} picture: {reason}")]
    Undecodable {
        format: PictureFormat,
        reason: String,
    },

    /// The two pictures of a pair must have the same size. Sizes are `(width, height)`.
    #[error(
        "pictures have different sizes: the off picture is {}x{}, the on picture is {}x{}",
        .off.0, .off.1, .on.0, .on.1
    )]
    DimensionMismatch { off: (u32, u32), on: (u32, u32) },

    /// A picture could not be written as JPEG, for example because it is empty.
    #[error("cannot encode the picture: {0}")]
    Encode(String),
}

/// Tells the format of a picture from its first bytes. This does not check that the picture can
/// be decoded.
pub fn detect_format(bytes: &[u8]) -> Result<PictureFormat, PictureError> {
    if bytes.starts_with(JPEG_SIGNATURE) {
        Ok(PictureFormat::Jpeg)
    } else if bytes.starts_with(PNG_SIGNATURE) {
        Ok(PictureFormat::Png)
    } else {
        Err(PictureError::UnsupportedFormat)
    }
}

/// Checks a JPEG or PNG picture's headers and returns its format and EXIF-oriented dimensions,
/// without decoding its pixels.
pub fn inspect_picture(bytes: &[u8]) -> Result<(PictureFormat, (u32, u32)), PictureError> {
    let format = detect_format(bytes)?;
    let undecodable = |error: ImageError| PictureError::Undecodable {
        format,
        reason: error.to_string(),
    };
    match format {
        PictureFormat::Jpeg => {
            let mut decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(undecodable)?;
            let size = decoder.dimensions();
            check_size(size)?;
            if !jpeg_has_end_marker(bytes) {
                return Err(PictureError::Undecodable {
                    format,
                    reason: "the data ends before the end of the picture".to_owned(),
                });
            }
            let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
            Ok((format, oriented_size(size, orientation)))
        }
        PictureFormat::Png => {
            if let Some(size) = png_header_size(bytes) {
                check_size(size)?;
            }
            let mut limits = Limits::no_limits();
            limits.max_image_width = Some(MAX_PICTURE_SIDE);
            limits.max_image_height = Some(MAX_PICTURE_SIDE);
            limits.max_alloc = Some(MAX_PNG_ALLOCATION);
            let mut decoder =
                PngDecoder::with_limits(Cursor::new(bytes), limits).map_err(undecodable)?;
            let size = decoder.dimensions();
            check_size(size)?;
            let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
            Ok((format, oriented_size(size, orientation)))
        }
    }
}

fn oriented_size((width, height): (u32, u32), orientation: Orientation) -> (u32, u32) {
    match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    }
}

/// Decodes a JPEG or PNG picture to RGB, with the EXIF orientation applied.
///
/// The orientation applied is not always the one OpenCV applies. Known cases:
///
/// - A PNG whose `eXIf` chunk comes after the image data. OpenCV reads the orientation from
///   it and rotates or flips the picture; this decoder does not.
/// - A JPEG whose orientation tag is stored as LONG instead of SHORT. OpenCV applies it; this
///   decoder does not.
/// - A picture with two EXIF segments. The orientation used can differ between OpenCV and this
///   decoder.
///
/// Other color types are converted as `cv2.imread(path, 1)` does: alpha is dropped (not
/// blended), gray is copied to all three channels and 16-bit samples keep their high byte.
///
/// Unlike OpenCV, which fills the missing part with gray, an incomplete JPEG is an error.
pub fn decode_picture(bytes: &[u8]) -> Result<RgbImage, PictureError> {
    let format = detect_format(bytes)?;
    let undecodable = |error: ImageError| PictureError::Undecodable {
        format,
        reason: error.to_string(),
    };
    match format {
        PictureFormat::Jpeg => {
            // Only reads the headers.
            let decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(undecodable)?;
            check_size(decoder.dimensions())?;
            if !jpeg_has_end_marker(bytes) {
                return Err(PictureError::Undecodable {
                    format,
                    reason: "the data ends before the end of the picture".to_owned(),
                });
            }
            decode_with(decoder).map_err(undecodable)
        }
        PictureFormat::Png => {
            // Checked before the decoder sees the header, so that it allocates nothing for an
            // oversize picture.
            if let Some(size) = png_header_size(bytes) {
                check_size(size)?;
            }
            let mut limits = Limits::no_limits();
            limits.max_image_width = Some(MAX_PICTURE_SIDE);
            limits.max_image_height = Some(MAX_PICTURE_SIDE);
            limits.max_alloc = Some(MAX_PNG_ALLOCATION);
            let decoder =
                PngDecoder::with_limits(Cursor::new(bytes), limits).map_err(undecodable)?;
            check_size(decoder.dimensions())?;
            decode_with(decoder).map_err(undecodable)
        }
    }
}

/// Encodes a colour picture as JPEG with quality 95.
pub fn encode_jpeg(picture: &RgbImage) -> Result<Vec<u8>, PictureError> {
    encode(
        picture.as_raw(),
        picture.dimensions(),
        ExtendedColorType::Rgb8,
    )
}

/// Encodes a grayscale picture as a grayscale JPEG with quality 95.
pub fn encode_gray_jpeg(picture: &GrayImage) -> Result<Vec<u8>, PictureError> {
    encode(
        picture.as_raw(),
        picture.dimensions(),
        ExtendedColorType::L8,
    )
}

fn encode(
    pixels: &[u8],
    (width, height): (u32, u32),
    color: ExtendedColorType,
) -> Result<Vec<u8>, PictureError> {
    if width == 0 || height == 0 {
        return Err(PictureError::Encode("the picture is empty".to_owned()));
    }
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
        .encode(pixels, width, height, color)
        .map_err(|error| PictureError::Encode(error.to_string()))?;
    Ok(bytes)
}

fn check_size((width, height): (u32, u32)) -> Result<(), PictureError> {
    if width > MAX_PICTURE_SIDE || height > MAX_PICTURE_SIDE {
        return Err(PictureError::TooLarge { width, height });
    }
    Ok(())
}

/// The size in the header of a PNG, if the data is long enough to have one.
fn png_header_size(bytes: &[u8]) -> Option<(u32, u32)> {
    // Signature (8), chunk length (4), chunk type (4), width (4), height (4).
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?))
}

/// Whether a JPEG reaches its end-of-image marker. The decoder accepts data that stops early, so
/// this is how a cut-off upload is noticed. Anything after the marker is ignored.
fn jpeg_has_end_marker(bytes: &[u8]) -> bool {
    const END_OF_IMAGE: u8 = 0xd9;

    // Skips the start-of-image marker.
    let mut position = 2;
    while let Some(&byte) = bytes.get(position) {
        position += 1;
        if byte != 0xff {
            // Compressed data.
            continue;
        }
        let Some(&marker) = bytes.get(position) else {
            break;
        };
        match marker {
            END_OF_IMAGE => return true,
            // Fill byte: the next byte may be the marker.
            0xff => {}
            // An escaped 0xff in compressed data, and markers without a length.
            0x00 | 0x01 | 0xd0..=0xd8 => position += 1,
            // A segment with a length. It is skipped as a whole, because it may contain another
            // picture (an EXIF thumbnail) with its own end marker.
            _ => {
                let Some(length) = bytes.get(position + 1..position + 3) else {
                    break;
                };
                position += 1 + usize::from(u16::from_be_bytes([length[0], length[1]]));
            }
        }
    }
    false
}

fn decode_with(mut decoder: impl ImageDecoder) -> Result<RgbImage, ImageError> {
    // Like OpenCV, ignore EXIF data that cannot be read.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = DynamicImage::from_decoder(decoder)?;
    let mut picture = DynamicImage::ImageRgb8(into_rgb8(picture));
    picture.apply_orientation(orientation);
    Ok(picture.into_rgb8())
}

/// Converts to RGB8 as OpenCV does.
fn into_rgb8(picture: DynamicImage) -> RgbImage {
    match picture {
        DynamicImage::ImageLuma16(_)
        | DynamicImage::ImageLumaA16(_)
        | DynamicImage::ImageRgb16(_)
        | DynamicImage::ImageRgba16(_) => {
            // `image` would round to the nearest 8-bit value, OpenCV drops the low byte.
            let wide = picture.into_rgb16();
            RgbImage::from_fn(wide.width(), wide.height(), |x, y| {
                image::Rgb(wide.get_pixel(x, y).0.map(|sample| (sample >> 8) as u8))
            })
        }
        // For 8-bit pictures `image` drops alpha and copies gray, as OpenCV does.
        other => other.into_rgb8(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_marker_is_found_and_trailing_data_ignored() {
        assert!(jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0xd9]));
        assert!(jpeg_has_end_marker(&[
            0xff, 0xd8, 0x12, 0xff, 0xd9, 1, 2, 3
        ]));
        // Fill bytes before the marker.
        assert!(jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0xff, 0xd9]));
    }

    #[test]
    fn end_marker_inside_a_segment_does_not_count() {
        // An APP1 segment of length 6 that holds an end marker, then nothing.
        let bytes = [0xff, 0xd8, 0xff, 0xe1, 0x00, 0x06, 0xff, 0xd9, 0x00, 0x00];
        assert!(!jpeg_has_end_marker(&bytes));
    }

    #[test]
    fn escaped_bytes_and_restart_markers_are_not_the_end() {
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0x00, 0xd9]));
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0xd0, 0xd9]));
    }

    #[test]
    fn cut_off_data_has_no_end_marker() {
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8]));
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8, 0xff]));
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0xe0]));
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0xe0, 0xff]));
        assert!(!jpeg_has_end_marker(&[0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff]));
    }
}
