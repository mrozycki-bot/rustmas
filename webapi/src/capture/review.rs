//! Looking at what has been captured: the state of sessions, the detections of completed views and
//! the positions computed from them. Everything here blocks.

use log::info;
use rustmas_light_detection::{
    Detection, View, compute_2d, compute_3d_around_trunk, read_coordinates, write_positions,
};
use webapi_model::capture::{
    CaptureAttemptStatus, CaptureKind, CaptureLightDetection, CaptureLightsRequest,
    CaptureSessionState, CaptureSessionSummary, CaptureTrunkAxes, CaptureTrunkRequest, CaptureView,
    CaptureViewDetections, CaptureViewStatus,
};

use super::{
    CaptureError,
    storage::{Attempt, Session, SessionId, Storage, StorageError},
};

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

fn attempt_status(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
    view: CaptureView,
    attempt: &Attempt,
) -> CaptureAttemptStatus {
    let measured: Result<Vec<Detection>, StorageError> = if attempt.is_complete() {
        storage
            .attempt(id, view, attempt.number)
            .load_view_csv(session.light_count)
            .map(|(_, detections)| detections)
    } else {
        Ok(attempt.measurements.iter().map(Into::into).collect())
    };
    let (detected, problem) = match measured {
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
        problem,
    }
}

/// An overview of a session. `None` if it doesn't exist anymore. A damaged one is reported as
/// such.
pub fn summary(storage: &Storage, id: &SessionId, active: bool) -> Option<CaptureSessionSummary> {
    let mut summary = CaptureSessionSummary {
        id: id.as_str().to_owned(),
        state: if active {
            CaptureSessionState::Active
        } else {
            CaptureSessionState::Inactive
        },
        kind: None,
        light_count: None,
        created_at: None,
        completed_views: Vec::new(),
        complete: false,
        size_bytes: storage.size(id),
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
            summary.complete = summary.completed_views.len() == session.kind.views().len();
            summary.kind = Some(session.kind);
            summary.light_count = Some(session.light_count);
            summary.created_at = Some(session.created_at);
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
        .attempt(id, view, attempt.number)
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
        .attempt(id, view, attempt.number)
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
    let before = attempt.rejected.clone();
    for &light in lights {
        if reject {
            attempt.rejected.insert(light);
        } else {
            attempt.rejected.remove(&light);
        }
    }
    if attempt.rejected != before {
        for detection in &mut answer.detections {
            detection.rejected = attempt.rejected.contains(&detection.index);
        }
        storage.save(id, &session)?;
    }
    Ok(answer)
}

/// The positions computed from a session.
pub struct Computed {
    pub points: Vec<(f64, f64, f64)>,
    /// `points` as a points file.
    pub csv: Vec<u8>,
    /// Which axes are centered on the trunk.
    pub trunk: CaptureTrunkAxes,
}

/// Computes the positions of the lights from the latest completed attempt of every view. Rejected
/// detections count as not found. The trunk is in the middle if it has been marked.
pub fn compute(
    storage: &Storage,
    id: &SessionId,
    session: &Session,
) -> Result<Computed, CaptureError> {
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

    let measurements = |view: CaptureView| -> Result<Vec<Detection>, CaptureError> {
        let attempt = completed(session, view)?;
        let (_, mut detections) = storage
            .attempt(id, view, attempt.number)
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

    let internal = |e: rustmas_light_detection::CsvError| CaptureError::Internal(e.to_string());
    let mut csv = Vec::new();
    write_positions(&mut csv, &positions).map_err(internal)?;
    // Reading them back also checks that every coordinate is a number.
    let points = read_coordinates(csv.as_slice())
        .map_err(|e| CaptureError::Unprocessable(format!("the computation failed: {e}")))?;
    Ok(Computed {
        points,
        csv,
        trunk: axes,
    })
}
