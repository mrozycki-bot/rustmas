//! Looking at what has been captured: the state of sessions, the detections of completed views and
//! the positions computed from them. Everything here blocks.

use log::{info, warn};
use rustmas_light_detection::{
    Detection, POSITIONS_VERSION, PictureError, PictureFormat, RgbImage, View, compute_2d,
    compute_3d_around_trunk, decode_picture, encode_jpeg, mark_light,
};
use webapi_model::capture::{
    CaptureAttemptStatus, CaptureKind, CaptureLightDetection, CaptureLightsRequest,
    CaptureOutdated, CaptureSessionState, CaptureSessionSummary, CaptureSource, CaptureTrunkAxes,
    CaptureTrunkRequest, CaptureUsage, CaptureVersions, CaptureView, CaptureViewDetections,
    CaptureViewStatus,
};

use super::{
    CaptureError,
    storage::{Attempt, Picture, Positions, Session, SessionId, Storage, StorageError},
};
use crate::points::PointsSource;

pub fn view_statuses(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
) -> Vec<CaptureViewStatus> {
    session
        .kind
        .views()
        .iter()
        .map(|&view| {
            let status = |attempt| attempt_status(storage, id, session, view, attempt);
            CaptureViewStatus {
                view,
                latest: session.latest(view).map(status),
                completed: session.completed(view).map(status),
            }
        })
        .collect()
}

/// What has been measured in an attempt so far.
fn measured(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
    view: CaptureView,
    attempt: &Attempt,
) -> Result<Vec<Detection>, StorageError> {
    if attempt.is_complete() {
        let files = storage.files(id, view, attempt);
        let (_, detections) = files.load_view_csv(session.light_count)?;
        Ok(detections)
    } else {
        Ok(attempt.measurements.iter().map(Into::into).collect())
    }
}

/// The on picture of a light with its detection marked, or with `None` the reference picture with
/// those of all lights. They are drawn anew, as the detections can change.
pub fn marked_picture(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
    view: CaptureView,
    attempt: &Attempt,
    light: Option<usize>,
) -> Result<(Vec<u8>, PictureFormat), CaptureError> {
    let detections = measured(storage, id, session, view, attempt)?;
    // Nothing has been measured for a skipped light.
    let mut marks = detections
        .iter()
        .enumerate()
        .filter(|(index, _)| {
            light.is_none_or(|light| light == *index) && !attempt.skipped.contains(index)
        })
        .map(|(_, detection)| detection)
        .peekable();
    let picture = match light {
        Some(_) if marks.peek().is_none() => return Err(StorageError::NoSuchPicture.into()),
        Some(light) => Picture::On(light),
        None => Picture::ReferenceRaw,
    };
    let files = storage.files(id, view, attempt);
    let (bytes, _) = files.load_picture(picture)?;
    let mut picture: RgbImage = decode_picture(&bytes)
        .map_err(|e| StorageError::Damaged(format!("a picture cannot be read: {e}")))?;
    drop(bytes);
    for detection in marks {
        mark_light(&mut picture, detection);
    }
    let encoded =
        encode_jpeg(&picture).map_err(|e: PictureError| CaptureError::Internal(e.to_string()))?;
    Ok((encoded, PictureFormat::Jpeg))
}

/// Deletes the pictures of all attempts. What has been measured in them stays, and the positions.
/// An unfinished attempt at redoing a view can't go on without its pictures, so it is removed.
pub fn delete_pictures(
    storage: &Storage,
    id: &SessionId,
    mut session: Session,
) -> Result<Session, CaptureError> {
    require_all_views(&session)?;
    // From now on they can be computed from the measurements only.
    if stored_positions(storage, id, &session).is_none() {
        recalculate(storage, id, &session)?;
    }

    // First, so that after an interruption doing all of this again removes what is left.
    let unfinished = |attempts: &Vec<Attempt>| attempts.iter().any(|a| !a.is_complete());
    if session.views.values().any(unfinished) {
        for attempts in session.views.values_mut() {
            attempts.retain(Attempt::is_complete);
        }
        storage.save(id, &session)?;
    }
    storage.remove_unknown_attempts(id, &session)?;

    // Before the pictures, so that the session never claims to have any which are gone.
    for attempt in session.views.values_mut().flatten() {
        attempt.pictures_deleted = true;
    }
    storage.save(id, &session)?;
    storage.remove_deleted_pictures(id, &session);
    Ok(session)
}

fn attempt_status(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
    view: CaptureView,
    attempt: &Attempt,
) -> CaptureAttemptStatus {
    let (detected, problem) = match measured(storage, id, session, view, attempt) {
        Ok(detections) => (
            Some(detections.iter().filter(|d| d.confident()).count()),
            None,
        ),
        Err(e) => (None, Some(e.to_string())),
    };
    CaptureAttemptStatus {
        attempt: attempt.number,
        step: attempt.step,
        detected,
        skipped: attempt.skipped.len(),
        rejected: attempt.rejected.len(),
        to_check: attempt.to_check.len(),
        outdated: attempt.is_complete() && attempt.detections_outdated(),
        pictures: !attempt.pictures_deleted,
        problem,
    }
}

/// An overview of a session. `None` if it doesn't exist anymore. A damaged one is reported as
/// such. `in_use` is what the active points are a copy of.
pub fn summary(
    storage: &Storage,
    id: &SessionId,
    active: bool,
    in_use: Option<&PointsSource>,
) -> Option<CaptureSessionSummary> {
    let mut summary = CaptureSessionSummary {
        id: id.as_str().to_owned(),
        state: if active {
            CaptureSessionState::Active
        } else {
            CaptureSessionState::Inactive
        },
        name: None,
        description: None,
        archived: false,
        // Whether a damaged session has changed can't be told.
        usage: if in_use.is_some_and(|source| source.session == id.as_str()) {
            CaptureUsage::InUse
        } else {
            CaptureUsage::Unused
        },
        source: CaptureSource::default(),
        kind: None,
        light_count: None,
        created_at: None,
        completed_views: Vec::new(),
        complete: false,
        size_bytes: storage.size(id),
        outdated: CaptureOutdated::default(),
        pictures: false,
        to_check: 0,
        recalculation: None,
        problem: None,
    };
    match storage.load(id) {
        Ok(session) => {
            summary.completed_views = session
                .kind
                .views()
                .iter()
                .copied()
                .filter(|&view| session.completed(view).is_some())
                .collect();
            summary.source = session.source;
            summary.complete = session.source == CaptureSource::Imported
                || summary.completed_views.len() == session.kind.views().len();
            let positions = stored_positions(storage, id, &session);
            summary.outdated = outdated(&session, positions.as_ref());
            summary.usage = usage(&session, positions.as_ref(), in_use);
            summary.archived = session.archived;
            summary.pictures = session.has_pictures();
            let views = session.kind.views().iter();
            summary.to_check = views
                .filter_map(|&view| Some(session.completed(view)?.to_check.len()))
                .sum();
            summary.kind = Some(session.kind);
            summary.light_count = Some(session.light_count);
            summary.created_at = Some(session.created_at);
            summary.name = session.name;
            summary.description = session.description;
        }
        Err(StorageError::NoSuchSession) => return None,
        Err(e) => {
            summary.state = CaptureSessionState::Damaged;
            summary.problem = Some(e.to_string());
        }
    }
    Some(summary)
}

fn completed(session: &Session, view: CaptureView) -> Result<&Attempt, CaptureError> {
    session
        .completed(view)
        .ok_or_else(|| CaptureError::Unprocessable(format!("the {view} view is not complete")))
}

/// The view CSV of the latest completed attempt of a view, as it was measured.
pub fn view_csv(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
    view: CaptureView,
) -> Result<Vec<u8>, CaptureError> {
    let attempt = completed(session, view)?;
    let (content, _) = storage
        .files(id, view, attempt)
        .load_view_csv(session.light_count)?;
    Ok(content)
}

/// The detections of the latest completed attempt of a view.
pub fn detections(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
    view: CaptureView,
) -> Result<CaptureViewDetections, CaptureError> {
    let attempt = completed(session, view)?;
    let (_, detections) = storage
        .files(id, view, attempt)
        .load_view_csv(session.light_count)?;
    // Loading the session checks that completed attempts have a size.
    let (width, height) = attempt.size.unwrap_or_default();
    Ok(CaptureViewDetections {
        attempt: attempt.number,
        width,
        height,
        detections: detections
            .iter()
            .enumerate()
            .map(|(index, detection)| CaptureLightDetection {
                index,
                x: detection.inner.0,
                y: detection.inner.1,
                confidence: detection.confidence,
                detected: detection.confident(),
                skipped: attempt.skipped.contains(&index),
                rejected: attempt.rejected.contains(&index),
                to_check: attempt.to_check.contains(&index),
            })
            .collect(),
        trunk: attempt.trunk,
    })
}

/// Refuses a change which was meant for another attempt than `current`, the latest completed one.
fn check_attempt(view: CaptureView, meant: Option<u32>, current: u32) -> Result<(), CaptureError> {
    match meant {
        Some(attempt) if attempt != current => Err(CaptureError::Conflict(format!(
            "the request is about attempt {attempt} of the {view} view, but the latest completed \
             one is attempt {current}"
        ))),
        _ => Ok(()),
    }
}

/// Marks where the trunk is in the pictures of the latest completed attempt of a view, or removes
/// the mark.
pub fn set_trunk(
    storage: &Storage,
    id: &SessionId,
    mut session: Session,
    view: CaptureView,
    change: &CaptureTrunkRequest,
) -> Result<CaptureViewDetections, CaptureError> {
    if session.kind != CaptureKind::ThreeD {
        return Err(CaptureError::Unprocessable(
            "only a 3d session has a trunk".into(),
        ));
    }
    // Fails before changing anything if the answer couldn't be given.
    let mut answer = detections(storage, id, &session, view)?;
    check_attempt(view, change.attempt, answer.attempt)?;
    if let Some(trunk) = change.trunk
        && (trunk.x >= answer.width || trunk.y >= answer.height)
    {
        return Err(CaptureError::InvalidInput(format!(
            "({}, {}) is outside of the pictures, which have {} x {} pixels",
            trunk.x, trunk.y, answer.width, answer.height
        )));
    }

    if answer.trunk != change.trunk {
        let attempt = session.completed_mut(view).ok_or_else(|| {
            CaptureError::Unprocessable(format!("the {view} view is not complete"))
        })?;
        attempt.trunk = change.trunk;
        answer.trunk = change.trunk;
        session.inputs_changed();
        storage.save(id, &session)?;
    }
    Ok(answer)
}

/// Rejects or restores detections of the latest completed attempt of a view. Either all of the
/// lights are changed or none.
pub fn set_rejected(
    storage: &Storage,
    id: &SessionId,
    mut session: Session,
    view: CaptureView,
    change: &CaptureLightsRequest,
    reject: bool,
) -> Result<CaptureViewDetections, CaptureError> {
    let lights = &change.lights;
    if let Some(light) = lights.iter().find(|&&light| light >= session.light_count) {
        return Err(CaptureError::InvalidInput(format!(
            "there is no light {light}, the session has {} lights",
            session.light_count
        )));
    }
    // Fails before changing anything if the answer couldn't be given.
    let mut answer = detections(storage, id, &session, view)?;
    check_attempt(view, change.attempt, answer.attempt)?;

    let attempt = session
        .completed_mut(view)
        .ok_or_else(|| CaptureError::Unprocessable(format!("the {view} view is not complete")))?;
    let before = attempt.clone();
    for &light in lights {
        attempt.to_check.remove(&light);
        if reject {
            attempt.rejected.insert(light);
        } else {
            attempt.rejected.remove(&light);
        }
    }
    let rejected_changed = attempt.rejected != before.rejected;
    if rejected_changed || attempt.to_check != before.to_check {
        for detection in &mut answer.detections {
            detection.rejected = attempt.rejected.contains(&detection.index);
            detection.to_check = attempt.to_check.contains(&detection.index);
        }
        if rejected_changed {
            session.inputs_changed();
        }
        storage.save(id, &session)?;
    }
    Ok(answer)
}

/// The positions of the lights: the stored ones, or if what they are computed from has changed since,
/// new ones, which are stored then. A newer algorithm alone doesn't change the positions, see
/// [`recalculate`].
pub fn positions(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
) -> Result<Positions, CaptureError> {
    if session.source == CaptureSource::Imported {
        let positions = storage.load_positions(id, session.light_count)?;
        return positions.ok_or_else(|| {
            StorageError::Damaged("the imported positions are missing".into()).into()
        });
    }
    match storage.load_positions(id, session.light_count) {
        Ok(Some(positions)) if positions.inputs_revision == session.inputs_revision => {
            return Ok(positions);
        }
        Ok(_) => {}
        Err(e) => warn!("Capture session {id}: computing the positions again: {e}"),
    }
    let positions = compute(storage, id, session)?;
    if let Err(e) = storage.save_positions(id, &positions) {
        // They can be computed again.
        warn!("Capture session {id}: the positions are not stored: {e}");
    }
    Ok(positions)
}

/// Computes the positions again from the measurements, and stores them.
pub fn recalculate(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
) -> Result<(), CaptureError> {
    let positions = compute(storage, id, session)?;
    storage.save_positions(id, &positions)?;
    Ok(())
}

/// The stored positions, if they are for the current detections and can be read.
pub fn stored_positions(storage: &Storage, id: &SessionId, session: &Session) -> Option<Positions> {
    storage
        .load_positions(id, session.light_count)
        .ok()
        .flatten()
        .filter(|positions| positions.inputs_revision == session.inputs_revision)
}

/// What a newer algorithm could change, given the [`stored_positions`]. Positions which have to be
/// computed anyway, because there are none for the current detections, are not outdated.
pub fn outdated(session: &Session, positions: Option<&Positions>) -> CaptureOutdated {
    let mut completed = session
        .kind
        .views()
        .iter()
        .filter_map(|&view| session.completed(view));
    if session.source == CaptureSource::Imported {
        return CaptureOutdated::default();
    }
    CaptureOutdated {
        detections: completed.any(Attempt::detections_outdated),
        positions: positions.is_some_and(|positions| {
            positions
                .positions_version
                .is_none_or(|version| version < POSITIONS_VERSION)
        }),
    }
}

/// Whether the active points, a copy of `in_use`, come from the session, and are what it would
/// give now.
pub fn usage(
    session: &Session,
    positions: Option<&Positions>,
    in_use: Option<&PointsSource>,
) -> CaptureUsage {
    let Some(source) = in_use.filter(|source| source.session == session.id) else {
        return CaptureUsage::Unused;
    };
    // Missing positions will be computed again from the same detections.
    let same_version =
        positions.is_none_or(|positions| positions.positions_version == source.positions_version);
    if source.inputs_revision == session.inputs_revision
        && source.offset == session.offset
        && same_version
    {
        CaptureUsage::InUse
    } else {
        CaptureUsage::InUseChanged
    }
}

/// Which algorithms the positions come from.
pub fn versions(session: &Session, positions: &Positions) -> CaptureVersions {
    CaptureVersions {
        positions: positions.positions_version,
        detections: session
            .kind
            .views()
            .iter()
            .filter_map(|&view| Some((view, session.completed(view)?.detection_version)))
            .collect(),
    }
}

pub fn require_all_views(session: &Session) -> Result<(), CaptureError> {
    let missing: Vec<CaptureView> = session
        .kind
        .views()
        .iter()
        .copied()
        .filter(|&view| session.completed(view).is_none())
        .collect();
    if !missing.is_empty() {
        return Err(CaptureError::MissingViews(missing));
    }
    Ok(())
}

/// Computes the positions of the lights from the latest completed attempt of every view. Rejected
/// detections count as not found. The trunk is in the middle if it has been marked.
pub fn compute(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
) -> Result<Positions, CaptureError> {
    require_all_views(session)?;

    let measurements = |view: CaptureView| -> Result<Vec<Detection>, CaptureError> {
        let attempt = completed(session, view)?;
        let (_, mut detections) = storage
            .files(id, view, attempt)
            .load_view_csv(session.light_count)?;
        // Before the computation, so that a rejected detection has no influence at all.
        for &light in &attempt.rejected {
            if let Some(detection) = detections.get_mut(light) {
                detection.confidence = 0.0;
            }
        }
        Ok(detections)
    };

    let trunk = |view: CaptureView| {
        let trunk = session.completed(view)?.trunk?;
        Some((trunk.x as usize, trunk.y as usize))
    };

    let mut axes = CaptureTrunkAxes::default();
    let positions = match session.kind {
        CaptureKind::ThreeD => compute_3d_around_trunk(
            [
                &measurements(CaptureView::Front)?,
                &measurements(CaptureView::Right)?,
                &measurements(CaptureView::Back)?,
                &measurements(CaptureView::Left)?,
            ],
            [
                trunk(CaptureView::Front),
                trunk(CaptureView::Right),
                trunk(CaptureView::Back),
                trunk(CaptureView::Left),
            ],
        )
        .map(|tree| {
            let order = tree.order;
            axes = CaptureTrunkAxes {
                x: tree.trunk_x,
                z: tree.trunk_z,
            };
            if order != [View::Front, View::Right, View::Back, View::Left] {
                let [_, right, back, left] = order;
                info!(
                    "Capture session {id}: the views were taken in another order: the {right} view \
                     is from the right, the {back} view from the back and the {left} view from the \
                     left. The positions take this into account."
                );
            }
            tree.positions
        }),
        CaptureKind::TwoD => compute_2d(&measurements(CaptureView::Front)?),
    }
    .map_err(|e| CaptureError::Unprocessable(e.to_string()))?;

    let points = positions
        .iter()
        .map(|position| {
            let [x, y, z] = [0, 1, 2].map(|axis| position.inner[axis]);
            position.confident().then_some((x, y, z))
        })
        .collect::<Vec<_>>();
    if let Some(light) = points.iter().position(|point| {
        point.is_some_and(|(x, y, z)| !(x.is_finite() && y.is_finite() && z.is_finite()))
    }) {
        return Err(CaptureError::Unprocessable(format!(
            "the computation failed: the position of light {light} is not a number"
        )));
    }
    Ok(Positions {
        inputs_revision: session.inputs_revision,
        positions_version: Some(POSITIONS_VERSION),
        trunk: axes,
        points,
    })
}
