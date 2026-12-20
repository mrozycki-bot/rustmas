//! What accepting an upload, skipping a light or retaking its pictures does to a session: which
//! files get written and which step comes next. Everything here blocks.
//!
//! `session.json` is written last, so that a failure or an interruption at any point leaves the
//! expected step as it was, and the same step can be done again.

use lightfx::{Color, Frame};
use rustmas_light_detection::{
    Detection, NOT_DETECTED, PictureError, PictureFormat, RgbImage, decode_picture, detect_format,
    detect_light, detect_light_with_stages, encode_jpeg, inspect_picture, mark_light, to_grayscale,
};
use webapi_model::capture::{CapturePicture, CaptureStep, CaptureView};

use super::{
    CaptureError,
    storage::{Attempt, AttemptFiles, Measurement, Picture, Session, SessionId, Storage},
};

/// Brightness of the lights while the camera is positioned and for the reference picture.
const ALL_LIGHTS_BRIGHTNESS: u8 = 128;

/// All lights on, for positioning the camera and for the reference picture.
pub fn all_lights(light_count: usize) -> Frame {
    Frame::new(light_count, Color::gray(ALL_LIGHTS_BRIGHTNESS))
}

/// What step follows when `step` is accepted.
pub fn next_step(step: CaptureStep, light_count: usize) -> CaptureStep {
    match step {
        CaptureStep::Light {
            index,
            picture: CapturePicture::Off,
        } => CaptureStep::Light {
            index,
            picture: CapturePicture::On,
        },
        CaptureStep::Light { index, .. } if index + 1 < light_count => CaptureStep::Light {
            index: index + 1,
            picture: CapturePicture::Off,
        },
        CaptureStep::Light { .. } => CaptureStep::Reference,
        CaptureStep::Reference | CaptureStep::Complete => CaptureStep::Complete,
    }
}

/// Validates a picture's format, headers and dimensions without decoding its pixels.
pub fn check_picture_header(
    expected_size: Option<(u32, u32)>,
    bytes: &[u8],
) -> Result<(), CaptureError> {
    let rejected = |error: PictureError| match error {
        PictureError::UnsupportedFormat => CaptureError::UnsupportedPicture(error.to_string()),
        error => CaptureError::Unprocessable(error.to_string()),
    };
    let (_format, size) = inspect_picture(bytes).map_err(rejected)?;
    if let Some(expected) = expected_size
        && expected != size
    {
        return Err(CaptureError::Unprocessable(format!(
            "the picture is {}x{}, but the earlier pictures of this attempt are {}x{}",
            size.0, size.1, expected.0, expected.1
        )));
    }
    Ok(())
}

/// What the lights have to show for a step. `None` if there is nothing to take a picture of.
pub fn frame_for(step: CaptureStep, light_count: usize) -> Option<Frame> {
    match step {
        CaptureStep::Light {
            index,
            picture: CapturePicture::Off,
        } => {
            debug_assert!(index < light_count);
            Some(Frame::new_black(light_count))
        }
        CaptureStep::Light {
            index,
            picture: CapturePicture::On,
        } => Some(Frame::new_black(light_count).with_pixel(index, Color::white())),
        CaptureStep::Reference => Some(all_lights(light_count)),
        CaptureStep::Complete => None,
    }
}

/// The attempt an upload belongs to, with where its files go.
struct Current<'a> {
    attempt: &'a mut Attempt,
    files: AttemptFiles,
    light_count: usize,
    debug_images: bool,
}

/// Applies a change to the latest attempt of a view and saves the session.
fn change<T>(
    storage: &Storage,
    id: &SessionId,
    mut session: Session,
    view: CaptureView,
    apply: impl FnOnce(Current) -> Result<T, CaptureError>,
) -> Result<(T, CaptureStep), CaptureError> {
    let light_count = session.light_count;
    let debug_images = session.debug_images;
    let attempt = session
        .latest_mut(view)
        .ok_or_else(|| CaptureError::Conflict(format!("the {view} view has not been started")))?;
    let files = storage.attempt(id, view, attempt.number);
    let result = apply(Current {
        attempt: &mut *attempt,
        files,
        light_count,
        debug_images,
    })?;
    let step = attempt.step;
    storage.save(id, &session)?;
    Ok((result, step))
}

/// Saves the picture of a light which is off.
pub fn accept_off(
    storage: &Storage,
    id: &SessionId,
    session: Session,
    view: CaptureView,
    index: usize,
    bytes: &[u8],
) -> Result<CaptureStep, CaptureError> {
    let ((), step) = change(storage, id, session, view, |current| {
        let (picture, format) = decode(bytes)?;
        let size = check_size(current.attempt, &picture)?;
        current
            .files
            .save_picture(Picture::Off(index), format, bytes)?;
        current.attempt.size = Some(size);
        current.attempt.step = CaptureStep::Light {
            index,
            picture: CapturePicture::On,
        };
        Ok(())
    })?;
    Ok(step)
}

/// Saves the picture of a light which is on, and finds the light in it.
pub fn accept_on(
    storage: &Storage,
    id: &SessionId,
    session: Session,
    view: CaptureView,
    index: usize,
    bytes: &[u8],
) -> Result<(Detection, CaptureStep), CaptureError> {
    change(storage, id, session, view, |current| {
        let (mut on, format) = decode(bytes)?;
        let size = check_size(current.attempt, &on)?;
        let off = saved_off_picture(&current.files, index)?;
        let off_gray = to_grayscale(&off);
        drop(off);
        let on_gray = to_grayscale(&on);

        let (detection, stages) = if current.debug_images {
            let (detection, stages) =
                detect_light_with_stages(&off_gray, &on_gray).map_err(stored_off_picture)?;
            (detection, Some(stages))
        } else {
            let detection = detect_light(&off_gray, &on_gray).map_err(stored_off_picture)?;
            (detection, None)
        };
        drop((off_gray, on_gray));

        current
            .files
            .save_picture(Picture::On(index), format, bytes)?;
        for stage in stages.into_iter().flatten() {
            let encoded = stage.picture.encode_jpeg().map_err(cannot_encode)?;
            current.files.save_picture(
                Picture::Stage(index, stage.name),
                PictureFormat::Jpeg,
                &encoded,
            )?;
        }
        mark_light(&mut on, &detection);
        save_jpeg(&current.files, Picture::Marked(index), &on)?;

        current.attempt.size = Some(size);
        record(current.attempt, current.light_count, &detection);
        Ok(detection)
    })
}

/// Records a light as not detected and moves on.
pub fn skip(
    storage: &Storage,
    id: &SessionId,
    session: Session,
    view: CaptureView,
    index: usize,
) -> Result<CaptureStep, CaptureError> {
    let ((), step) = change(storage, id, session, view, |current| {
        current.attempt.skipped.insert(index);
        record(current.attempt, current.light_count, &NOT_DETECTED);
        Ok(())
    })?;
    Ok(step)
}

/// Goes back to the off picture of a light whose off or on picture is expected, so that both are
/// taken anew. Nothing has been measured for that light yet.
pub fn retake(
    storage: &Storage,
    id: &SessionId,
    session: Session,
    view: CaptureView,
    index: usize,
) -> Result<CaptureStep, CaptureError> {
    let ((), step) = change(storage, id, session, view, |current| {
        current.attempt.step = CaptureStep::Light {
            index,
            picture: CapturePicture::Off,
        };
        Ok(())
    })?;
    Ok(step)
}

/// Saves the reference picture and the view CSV, which completes the view.
pub fn accept_reference(
    storage: &Storage,
    id: &SessionId,
    session: Session,
    view: CaptureView,
    bytes: &[u8],
) -> Result<CaptureStep, CaptureError> {
    let ((), step) = change(storage, id, session, view, |current| {
        let (mut picture, format) = decode(bytes)?;
        let size = check_size(current.attempt, &picture)?;
        current
            .files
            .save_picture(Picture::ReferenceRaw, format, bytes)?;

        let detections: Vec<Detection> = current
            .attempt
            .measurements
            .iter()
            .map(Into::into)
            .collect();
        for (index, detection) in detections.iter().enumerate() {
            // Nothing has been measured for a skipped light.
            if !current.attempt.skipped.contains(&index) {
                mark_light(&mut picture, detection);
            }
        }
        save_jpeg(&current.files, Picture::Reference, &picture)?;
        current.files.save_view_csv(&detections)?;
        // Before the session says that the view is complete.
        current.files.sync()?;

        current.attempt.size = Some(size);
        current.attempt.measurements.clear();
        current.attempt.step = CaptureStep::Complete;
        Ok(())
    })?;
    Ok(step)
}

/// Adds the measurement of the next light and moves on.
fn record(attempt: &mut Attempt, light_count: usize, detection: &Detection) {
    attempt.measurements.push(Measurement::from(detection));
    let next = attempt.measurements.len();
    attempt.step = if next < light_count {
        CaptureStep::Light {
            index: next,
            picture: CapturePicture::Off,
        }
    } else {
        CaptureStep::Reference
    };
}

fn decode(bytes: &[u8]) -> Result<(RgbImage, PictureFormat), CaptureError> {
    let rejected = |error: PictureError| match error {
        PictureError::UnsupportedFormat => CaptureError::UnsupportedPicture(error.to_string()),
        error => CaptureError::Unprocessable(error.to_string()),
    };
    let format = detect_format(bytes).map_err(rejected)?;
    let picture = decode_picture(bytes).map_err(rejected)?;
    Ok((picture, format))
}

/// All pictures of an attempt must have the size of its first one.
fn check_size(attempt: &Attempt, picture: &RgbImage) -> Result<(u32, u32), CaptureError> {
    let size = picture.dimensions();
    match attempt.size {
        Some(expected) if expected != size => Err(CaptureError::Unprocessable(format!(
            "the picture is {}x{}, but the earlier pictures of this attempt are {}x{}",
            size.0, size.1, expected.0, expected.1
        ))),
        _ => Ok(size),
    }
}

fn saved_off_picture(files: &AttemptFiles, index: usize) -> Result<RgbImage, CaptureError> {
    let (bytes, _) = files
        .load_picture(Picture::Off(index))
        .map_err(stored_off_picture)?;
    decode_picture(&bytes).map_err(stored_off_picture)
}

/// The off picture was fine when it was accepted, so something has happened to it since.
fn stored_off_picture(error: impl std::fmt::Display) -> CaptureError {
    CaptureError::Unprocessable(format!(
        "the stored off picture cannot be used, skip the light or start the view again: {error}"
    ))
}

fn cannot_encode(error: PictureError) -> CaptureError {
    CaptureError::Internal(error.to_string())
}

fn save_jpeg(files: &AttemptFiles, kind: Picture, picture: &RgbImage) -> Result<(), CaptureError> {
    let encoded = encode_jpeg(picture).map_err(cannot_encode)?;
    files.save_picture(kind, PictureFormat::Jpeg, &encoded)?;
    Ok(())
}
