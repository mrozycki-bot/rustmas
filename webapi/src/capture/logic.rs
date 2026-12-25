//! The capture sessions.
//!
//! Requests of a session are carried out one at a time, except for waiting for the lights. Changes
//! must not be cancelled half way: the caller runs them with [`crate::requests::detached`].

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use actix_web::web;
use log::{info, warn};
use rustmas_animator::{ControllerError, LightsReservation, ShowError};
use rustmas_light_detection::PictureFormat;
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore};
use webapi_model::capture::{
    CaptureDetailsRequest, CaptureDetection, CaptureLightsRequest, CaptureOffset, CapturePicture,
    CaptureRecalculateRequest, CaptureRecalculationSource, CaptureResult, CaptureSessionList,
    CaptureSessionStatus, CaptureSource, CaptureStep, CaptureStepResponse, CaptureTrunkRequest,
    CaptureView, CaptureViewDetections, CreateCaptureSessionRequest,
    MAX_CAPTURE_DESCRIPTION_LENGTH, MAX_CAPTURE_LIGHT_COUNT, MAX_CAPTURE_NAME_LENGTH,
    ReplacePointsResponse,
};

use super::{
    CaptureError,
    lights::{ActiveSession, PendingShow, RequestGuard},
    protocol,
    recalculation::{Found, Recalculations, Run, Work},
    review,
    storage::{Attempt, NewSession, Picture, Positions, Session, SessionId, Storage, StorageError},
};
use crate::{
    AnimationController, animations,
    config::CaptureConfig,
    points::{PointsSource, PointsStore, replace_active_points},
    requests::blocking,
    state::SharedState,
};

pub struct Logic {
    storage: Storage,
    controller: web::Data<AnimationController>,
    points: web::Data<PointsStore>,
    animations: web::Data<animations::Logic>,
    state: SharedState,
    /// Number of physical light controllers.
    endpoint_count: usize,
    lights: ActiveSession,
    /// One lock per session, so that its requests don't interleave.
    locks: Mutex<HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>>,
    /// Allows one picture to be worked on at a time, which limits memory use.
    processing: Arc<Semaphore>,
    recalculations: Recalculations,
}

/// A light upload whose lights have already been switched for the next step while the picture is
/// still being processed.
pub struct StartedUpload {
    pub lights_ready: bool,
    pub finish: tokio::sync::oneshot::Receiver<Result<CaptureStepResponse, CaptureError>>,
}

/// A picture which clients can ask for.
#[derive(Debug, Clone, Copy)]
pub enum RequestedPicture {
    /// As it is saved. It never changes in an attempt.
    Saved(Picture),
    /// The on picture of a light with its detection marked.
    Marked(usize),
    /// The reference picture with all detections marked.
    Reference,
}

/// A request of a session, holding its lock.
struct SessionRequest {
    lock: OwnedMutexGuard<()>,
    /// Keeps the idle timeout from running.
    _guard: RequestGuard,
    session: Session,
}

impl Logic {
    /// `endpoint_count` is the number of physical light controllers of `controller`.
    pub fn new(
        config: &CaptureConfig,
        endpoint_count: usize,
        controller: web::Data<AnimationController>,
        points: web::Data<PointsStore>,
        animations: web::Data<animations::Logic>,
        state: SharedState,
    ) -> Self {
        let idle_timeout = Duration::from_secs(config.idle_timeout_seconds.get());
        Self {
            storage: Storage::new(&config.path),
            controller,
            points,
            animations,
            endpoint_count,
            lights: ActiveSession::new(idle_timeout, state.clone()),
            state,
            locks: Mutex::default(),
            processing: Arc::new(Semaphore::new(1)),
            recalculations: Recalculations::default(),
        }
    }

    /// Replaces the idle timeout with one which tests can wait for.
    #[cfg(test)]
    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.lights = ActiveSession::new(idle_timeout, self.state.clone());
        self
    }

    /// Keeps pictures from being worked on until the permit is dropped.
    #[cfg(test)]
    pub async fn pause_processing(&self) -> OwnedSemaphorePermit {
        self.processing_permit().await.unwrap()
    }

    pub async fn list(&self) -> Result<CaptureSessionList, CaptureError> {
        let storage = self.storage.clone();
        let holder = self.lights.holder();
        let in_use = self.points.source();
        let recalculations = self.recalculations.clone();
        let (sessions, available_space_bytes) = run(move || {
            let sessions = storage
                .ids()?
                .iter()
                .filter_map(|id| {
                    let active = holder.as_ref() == Some(id);
                    let mut summary = review::summary(&storage, id, active, in_use.as_ref())?;
                    summary.recalculation = recalculations.status(id);
                    Some(summary)
                })
                .collect();
            let available_space_bytes = storage.available_space_bytes();
            Ok((sessions, available_space_bytes))
        })
        .await?;
        Ok(CaptureSessionList {
            sessions,
            physical_endpoints: Some(self.endpoint_count),
            available_space_bytes,
        })
    }

    /// Creates a session and makes it the active one.
    pub async fn create(
        &self,
        request: CreateCaptureSessionRequest,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        if !(1..=MAX_CAPTURE_LIGHT_COUNT).contains(&request.light_count) {
            return Err(CaptureError::InvalidInput(format!(
                "light_count must be from 1 to {MAX_CAPTURE_LIGHT_COUNT}"
            )));
        }
        let name = request.name.map(valid_name).transpose()?;
        let controller = self.controller.lock().await;
        // Dropping the reservation releases it, if anything fails.
        let reservation = self.reserve(&controller).await?;
        let storage = self.storage.clone();
        let (id, session) = run(move || {
            Ok(storage.create(NewSession {
                kind: request.kind,
                light_count: request.light_count,
                debug_images: request.debug_images,
                source: CaptureSource::Captured,
                name,
                created_at: chrono::Utc::now(),
            })?)
        })
        .await?;
        info!(
            "Created capture session {id} for {} lights",
            session.light_count
        );
        self.lights.activate(id.clone(), reservation);
        self.state.captures_changed();
        drop(controller);
        self.describe(id, session).await
    }

    pub async fn status(&self, id: &SessionId) -> Result<CaptureSessionStatus, CaptureError> {
        let request = self.begin(id).await?;
        self.describe(id.clone(), request.session).await
    }

    /// Takes the lights for a session. They have to be set again before the next upload.
    pub async fn activate(&self, id: &SessionId) -> Result<CaptureSessionStatus, CaptureError> {
        let request = self.begin(id).await?;
        check_captured(&request.session)?;
        self.require_changeable(id, &request.session)?;
        {
            let controller = self.controller.lock().await;
            if self.lights.holder().as_ref() == Some(id) {
                self.lights.clear_ready(id);
            } else {
                let reservation = self.reserve(&controller).await?;
                self.lights.activate(id.clone(), reservation);
                self.state.captures_changed();
            }
        }
        self.describe(id.clone(), request.session).await
    }

    /// Gives the lights back, if the session holds them.
    pub async fn release(&self, id: &SessionId) -> Result<(), CaptureError> {
        match self.lock(id).await {
            Ok((_lock, _guard)) => self.release_lights(id).await,
            // Giving the lights back needs no files, so it works if those can't be accessed.
            Err(CaptureError::Internal(reason)) if self.lights.holder().as_ref() == Some(id) => {
                warn!("Releasing the lights of capture session {id} although {reason}");
                self.release_lights(id).await;
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Deletes a session with all its pictures. Works for damaged ones too.
    pub async fn delete(&self, id: &SessionId) -> Result<(), CaptureError> {
        let (_lock, _guard) = loop {
            // Not for a session which stays.
            self.require_unused(id)?;
            self.recalculations.cancel(id).await;
            // Not while waiting for the end of a recalculation, which needs the lock too.
            let lock = self.lock(id).await?;
            if !self.recalculations.is_running(id) {
                break lock;
            }
        };
        // Applying holds the lock of the session too.
        self.require_unused(id)?;
        self.release_lights(id).await;
        let storage = self.storage.clone();
        let deleted = id.clone();
        run(move || Ok(storage.delete(&deleted)?)).await?;
        info!("Deleted capture session {id}");
        self.state.captures_changed();
        self.locks().remove(id);
        self.recalculations.forget(id);
        Ok(())
    }

    /// Changes the name or the description.
    pub async fn set_details(
        &self,
        id: &SessionId,
        change: CaptureDetailsRequest,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let name = match change.name {
            Some(Some(name)) => Some(Some(valid_name(name)?)),
            other => other,
        };
        let description = match change.description {
            Some(Some(description)) => Some(valid_description(description)?),
            other => other,
        };
        let request = self.begin(id).await?;
        self.require_changeable(id, &request.session)?;
        self.update(id, request, |session| {
            if let Some(name) = name {
                session.name = name;
            }
            if let Some(description) = description {
                session.description = description;
            }
        })
        .await
    }

    /// Sets what is subtracted from the positions. The active points only change when the session is
    /// applied.
    pub async fn set_offset(
        &self,
        id: &SessionId,
        offset: CaptureOffset,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let offset = [offset.x, offset.y, offset.z];
        if !offset.iter().all(|v| v.abs() <= MAX_OFFSET) {
            return Err(CaptureError::InvalidInput(format!(
                "the offset must be from -{MAX_OFFSET} to {MAX_OFFSET} on every axis"
            )));
        }
        let request = self.begin(id).await?;
        self.require_changeable(id, &request.session)?;
        self.update(id, request, |session| session.offset = offset)
            .await
    }

    /// Archives a session, or takes it back. Doing so again changes nothing.
    pub async fn set_archived(
        &self,
        id: &SessionId,
        archived: bool,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let request = self.begin(id).await?;
        self.require_no_recalculation(id)?;
        if archived {
            self.require_inactive(id)?;
            self.require_unused(id)?;
        }
        self.update(id, request, |session| session.archived = archived)
            .await
    }

    /// Changes something of a session which has no influence on the computed positions.
    async fn update(
        &self,
        id: &SessionId,
        request: SessionRequest,
        change: impl FnOnce(&mut Session),
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let mut session = request.session;
        change(&mut session);
        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = run(move || {
            storage.save(&session_id, &session)?;
            Ok(session)
        })
        .await?;
        self.state.captures_changed();
        self.describe(id.clone(), session).await
    }

    /// Turns all lights on, so that the camera can be positioned. The lights have to be set again
    /// before the next upload.
    pub async fn aim(
        &self,
        id: &SessionId,
        view: CaptureView,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        self.require_active(id)?;
        let pending = self
            .show(id, protocol::all_lights(request.session.light_count))
            .await?;
        drop(request.lock);
        let generation = pending.generation;
        pending.wait().await.map_err(|e| {
            self.lights.report_error(generation, &e);
            lights_error(e)
        })?;
        self.status(id).await
    }

    /// Starts a new attempt at a view, once the lights are ready for its first picture.
    pub async fn start(
        &self,
        id: &SessionId,
        view: CaptureView,
    ) -> Result<CaptureStepResponse, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        self.require_active(id)?;
        let first_step = Attempt::new(1).step;
        let frame = protocol::frame_for(first_step, request.session.light_count)
            .expect("the first step needs a frame");
        let pending = self.show(id, frame).await?;
        drop(request.lock);

        let generation = pending.generation;
        pending.wait().await.map_err(|e| {
            self.lights.report_error(generation, &e);
            lights_error(e)
        })?;

        let (_lock, _guard) = self.lock(id).await?;
        if !self.lights.is_current(generation) {
            return Err(superseded());
        }
        let storage = self.storage.clone();
        let session_id = id.clone();
        let number = run(move || {
            let mut session = storage.load(&session_id)?;
            let number = storage.new_attempt_number(&session, &session_id, view)?;
            session
                .views
                .entry(view)
                .or_default()
                .push(Attempt::new(number));
            session.current_view = Some(view);
            storage.save(&session_id, &session)?;
            Ok(number)
        })
        .await?;
        info!("Capture session {id}: started attempt {number} of the {view} view");
        self.state.captures_changed();
        if !self.lights.mark_ready(generation) {
            return Err(superseded());
        }
        Ok(CaptureStepResponse {
            attempt: number,
            step: first_step,
            lights_ready: true,
            light_error: None,
            detection: None,
        })
    }

    /// Sets the lights for the expected step of the current view again.
    pub async fn sync(
        &self,
        id: &SessionId,
        view: CaptureView,
    ) -> Result<CaptureStepResponse, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        self.require_active(id)?;
        let step = current_step(&request.session, view)?;
        let attempt = latest_number(&request.session, view)?;
        let frame = protocol::frame_for(step, request.session.light_count)
            .ok_or_else(|| CaptureError::Conflict(format!("the {view} view is complete")))?;
        let pending = self.show(id, frame).await?;
        drop(request.lock);

        let generation = pending.generation;
        pending.wait().await.map_err(|e| {
            self.lights.report_error(generation, &e);
            lights_error(e)
        })?;
        if !self.lights.mark_ready(generation) {
            return Err(superseded());
        }
        Ok(CaptureStepResponse {
            attempt,
            step,
            lights_ready: true,
            light_error: None,
            detection: None,
        })
    }

    /// Accepts the off or on picture of a light. `attempt` is the one the client is capturing, if
    /// it says so, as for the other changes of an attempt.
    pub async fn upload_light(
        &self,
        id: &SessionId,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: Option<u32>,
        bytes: web::Bytes,
    ) -> Result<CaptureStepResponse, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        check_index(&request.session, index)?;
        self.expect_upload(
            id,
            &request.session,
            view,
            attempt,
            CaptureStep::Light { index, picture },
        )?;
        let attempt = latest_number(&request.session, view)?;

        let permit = self.processing_permit().await?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = request.session;
        let light_count = session.light_count;
        let (step, detection) = run(move || {
            let _permit = permit;
            match picture {
                CapturePicture::Off => {
                    let step =
                        protocol::accept_off(&storage, &session_id, session, view, index, &bytes)?;
                    Ok((step, None))
                }
                CapturePicture::On => {
                    let (detection, step) =
                        protocol::accept_on(&storage, &session_id, session, view, index, &bytes)?;
                    let detection = CaptureDetection {
                        index,
                        x: detection.inner.0,
                        y: detection.inner.1,
                        confidence: detection.confidence,
                    };
                    Ok((step, Some(detection)))
                }
            }
        })
        .await?;
        Ok(self
            .advance(id, request.lock, light_count, attempt, step, detection)
            .await)
    }

    /// Like [`Self::upload_light`], but switches the lights for the next step before processing
    /// the picture, so the caller can flush response headers and let the client take the next
    /// picture while this one is processed.
    pub async fn start_upload_light(
        &self,
        id: &SessionId,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: Option<u32>,
        bytes: web::Bytes,
    ) -> Result<StartedUpload, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        check_index(&request.session, index)?;
        let expected_step = CaptureStep::Light { index, picture };
        self.expect_upload(id, &request.session, view, attempt, expected_step)?;
        let expected_size = request.session.latest(view).and_then(|a| a.size);
        protocol::check_picture_header(expected_size, &bytes)?;

        let light_count = request.session.light_count;
        let next = protocol::next_step(expected_step, light_count);
        let (request, lights_ready, light_error) = match protocol::frame_for(next, light_count) {
            None => (request, true, None),
            Some(frame) => {
                let pending = self.show(id, frame).await?;
                drop(request.lock);
                let generation = pending.generation;
                let wait_outcome = match pending.wait().await {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        warn!("Capture session {id}: failed to set the lights: {e}");
                        self.lights.report_error(generation, &e);
                        Err(e.to_string())
                    }
                };
                let fresh = self.begin(id).await?;
                check_view(&fresh.session, view)?;
                check_index(&fresh.session, index)?;
                self.require_active(id)?;
                let current = current_step(&fresh.session, view)?;
                check_attempt(&fresh.session, view, attempt)?;
                if current != expected_step {
                    return Err(CaptureError::Conflict(format!(
                        "the expected step is {current}, not {expected_step}"
                    )));
                }
                let outcome = match wait_outcome {
                    Ok(()) if self.lights.mark_ready(generation) => Ok(()),
                    Ok(()) => Err(superseded().to_string()),
                    Err(e) => Err(e),
                };
                (fresh, outcome.is_ok(), outcome.err())
            }
        };
        let attempt_number = latest_number(&request.session, view)?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let processing = self.processing.clone();
        let lights = self.lights.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _lock = request.lock;
            let _guard = request._guard;
            let session = request.session;
            let result = async {
                let permit = processing
                    .acquire_owned()
                    .await
                    .map_err(|e| CaptureError::Internal(e.to_string()))?;
                let id_for_work = session_id.clone();
                let (step, detection) = run(move || {
                    let _permit = permit;
                    match picture {
                        CapturePicture::Off => {
                            let step = protocol::accept_off(
                                &storage,
                                &id_for_work,
                                session,
                                view,
                                index,
                                &bytes,
                            )?;
                            Ok((step, None))
                        }
                        CapturePicture::On => {
                            let (detection, step) = protocol::accept_on(
                                &storage,
                                &id_for_work,
                                session,
                                view,
                                index,
                                &bytes,
                            )?;
                            let detection = CaptureDetection {
                                index,
                                x: detection.inner.0,
                                y: detection.inner.1,
                                confidence: detection.confidence,
                            };
                            Ok((step, Some(detection)))
                        }
                    }
                })
                .await?;
                Ok(CaptureStepResponse {
                    attempt: attempt_number,
                    step,
                    lights_ready,
                    light_error,
                    detection,
                })
            }
            .await;
            if result.is_err() {
                lights.clear_ready(&session_id);
            }
            let _ = tx.send(result);
        });
        Ok(StartedUpload {
            lights_ready,
            finish: rx,
        })
    }

    /// Records a light as not detected and moves on to the next one.
    pub async fn skip(
        &self,
        id: &SessionId,
        view: CaptureView,
        index: usize,
        attempt: Option<u32>,
    ) -> Result<CaptureStepResponse, CaptureError> {
        let request = self.begin(id).await?;
        let attempt = self.expect_light(id, &request.session, view, attempt, index, "skip")?;

        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = request.session;
        let light_count = session.light_count;
        let step = run(move || protocol::skip(&storage, &session_id, session, view, index)).await?;
        info!("Capture session {id}: skipped light {index} in the {view} view");
        Ok(self
            .advance(id, request.lock, light_count, attempt, step, None)
            .await)
    }

    /// Goes back to the off picture of a light whose off or on picture is expected, so that both
    /// are taken anew, and sets the lights for it.
    pub async fn retake(
        &self,
        id: &SessionId,
        view: CaptureView,
        index: usize,
        attempt: Option<u32>,
    ) -> Result<CaptureStepResponse, CaptureError> {
        let request = self.begin(id).await?;
        let attempt = self.expect_light(id, &request.session, view, attempt, index, "retake")?;

        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = request.session;
        let light_count = session.light_count;
        let step =
            run(move || protocol::retake(&storage, &session_id, session, view, index)).await?;
        info!("Capture session {id}: retaking the pictures of light {index} in the {view} view");
        Ok(self
            .advance(id, request.lock, light_count, attempt, step, None)
            .await)
    }

    /// Accepts the reference picture, which completes the view.
    pub async fn upload_reference(
        &self,
        id: &SessionId,
        view: CaptureView,
        attempt: Option<u32>,
        bytes: web::Bytes,
    ) -> Result<CaptureStepResponse, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        self.expect_upload(id, &request.session, view, attempt, CaptureStep::Reference)?;
        let attempt = latest_number(&request.session, view)?;

        let permit = self.processing_permit().await?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = request.session;
        let light_count = session.light_count;
        let step = run(move || {
            let _permit = permit;
            protocol::accept_reference(&storage, &session_id, session, view, &bytes)
        })
        .await?;
        info!("Capture session {id}: completed the {view} view");
        self.state.captures_changed();
        Ok(self
            .advance(id, request.lock, light_count, attempt, step, None)
            .await)
    }

    /// A picture of `attempt` of a view, which has to be the latest attempt or the latest completed
    /// one, whose detections are reviewed. If it isn't given, that is the latest completed one for
    /// the reference picture without marks, and the latest one for the others.
    pub async fn picture(
        &self,
        id: &SessionId,
        view: CaptureView,
        picture: RequestedPicture,
        attempt: Option<u32>,
    ) -> Result<(Vec<u8>, PictureFormat), CaptureError> {
        let request = self.begin(id).await?;
        let session = request.session;
        check_view(&session, view)?;
        if let RequestedPicture::Marked(index)
        | RequestedPicture::Saved(
            Picture::Off(index) | Picture::On(index) | Picture::Stage(index, _),
        ) = picture
        {
            check_index(&session, index)?;
        }
        let (latest, completed) = (session.latest(view), session.completed(view));
        let attempt = match (attempt, picture) {
            (None, RequestedPicture::Saved(Picture::ReferenceRaw)) => completed,
            (None, _) => latest,
            (Some(number), _) if latest.is_some() => {
                let known = [latest, completed].into_iter().flatten();
                let named = known.into_iter().find(|attempt| attempt.number == number);
                Some(named.ok_or_else(|| {
                    CaptureError::Conflict(format!(
                        "attempt {number} is neither the latest nor the latest completed attempt \
                         of the {view} view"
                    ))
                })?)
            }
            (Some(_), _) => None,
        };
        let attempt = attempt
            .filter(|attempt| !attempt.pictures_deleted)
            .cloned()
            .ok_or(StorageError::NoSuchPicture)?;

        let light = match picture {
            RequestedPicture::Saved(picture) => {
                let files = self.storage.files(id, view, &attempt);
                return run(move || Ok(files.load_picture(picture)?)).await;
            }
            RequestedPicture::Marked(index) => Some(index),
            RequestedPicture::Reference => None,
        };
        let permit = self.processing_permit().await?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        run(move || {
            let _permit = permit;
            review::marked_picture(&storage, &session_id, &session, view, &attempt, light)
        })
        .await
    }

    /// Deletes all pictures of a session, which has positions only then.
    pub async fn delete_pictures(
        &self,
        id: &SessionId,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let request = self.begin(id).await?;
        self.require_inactive(id)?;
        check_captured(&request.session)?;
        self.require_changeable(id, &request.session)?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let session =
            run(move || review::delete_pictures(&storage, &session_id, request.session)).await?;
        info!("Deleted the pictures of capture session {id}");
        self.state.captures_changed();
        self.describe(id.clone(), session).await
    }

    pub async fn view_csv(
        &self,
        id: &SessionId,
        view: CaptureView,
    ) -> Result<Vec<u8>, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        run(move || review::view_csv(&storage, &session_id, &request.session, view)).await
    }

    pub async fn detections(
        &self,
        id: &SessionId,
        view: CaptureView,
    ) -> Result<CaptureViewDetections, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        run(move || review::detections(&storage, &session_id, &request.session, view)).await
    }

    /// Rejects or restores detections. This only changes data, so the session needs not be active.
    pub async fn set_rejected(
        &self,
        id: &SessionId,
        view: CaptureView,
        change: CaptureLightsRequest,
        reject: bool,
    ) -> Result<CaptureViewDetections, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        self.require_changeable(id, &request.session)?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let detections = run(move || {
            review::set_rejected(
                &storage,
                &session_id,
                request.session,
                view,
                &change,
                reject,
            )
        })
        .await?;
        self.state.captures_changed();
        Ok(detections)
    }

    /// Marks the trunk, or removes the mark. Like rejecting, this only changes data.
    pub async fn set_trunk(
        &self,
        id: &SessionId,
        view: CaptureView,
        change: CaptureTrunkRequest,
    ) -> Result<CaptureViewDetections, CaptureError> {
        let request = self.begin(id).await?;
        check_view(&request.session, view)?;
        self.require_changeable(id, &request.session)?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let detections =
            run(move || review::set_trunk(&storage, &session_id, request.session, view, &change))
                .await?;
        self.state.captures_changed();
        Ok(detections)
    }

    /// The positions of the lights. They are computed if anything has changed since they were last
    /// read, and stored, so this must not be cancelled half way either.
    pub async fn result(&self, id: &SessionId) -> Result<CaptureResult, CaptureError> {
        let request = self.begin(id).await?;
        let (session, positions) = self.positions(id, request.session).await?;
        Ok(CaptureResult {
            points: positions.for_animations(session.offset),
            trunk: positions.trunk,
            versions: review::versions(&session, &positions),
        })
    }

    /// Computes the positions again with the current algorithm, or starts finding the lights again in
    /// the pictures.
    pub async fn recalculate(
        &self,
        id: &SessionId,
        change: CaptureRecalculateRequest,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let request = self.begin(id).await?;
        self.require_inactive(id)?;
        check_captured(&request.session)?;
        self.require_changeable(id, &request.session)?;
        let session = request.session;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = match change.from {
            CaptureRecalculationSource::Detections => {
                let session = run(move || {
                    review::recalculate(&storage, &session_id, &session)?;
                    Ok(session)
                })
                .await?;
                self.recalculations.forget(id);
                info!("Capture session {id}: computed the positions again");
                session
            }
            CaptureRecalculationSource::Pictures => {
                // First, so that no other one is going on.
                let started = self.recalculations.start(id)?;
                let (work, session) = run(move || {
                    let work = Work::new(storage, session_id, session.clone())?;
                    Ok((work, session))
                })
                .await?;
                self.start_recalculation(id, started, work);
                session
            }
        };
        self.state.captures_changed();
        self.describe(id.clone(), session).await
    }

    /// Finds the lights in the pictures in a task of its own, one after the other. Meanwhile, nothing
    /// else can change the session, so its lock is needed only at the end.
    fn start_recalculation(&self, id: &SessionId, started: Run, work: Work) {
        let lights = work.lights();
        started.set_total(lights.len());
        info!(
            "Capture session {id}: finding the lights in {} pairs of pictures again",
            lights.len()
        );
        let work = Arc::new(work);
        let id = id.clone();
        let lock = self.locks().entry(id.clone()).or_default().clone();
        let processing = self.processing.clone();
        let state = self.state.clone();
        tokio::spawn(async move {
            let result: Result<_, CaptureError> = async {
                let mut found = Found::new();
                for (view, light) in lights {
                    if started.is_cancelled() {
                        return Ok(None);
                    }
                    // For one pair at a time, so that a capture going on waits for one at most.
                    let permit = processing
                        .clone()
                        .acquire_owned()
                        .await
                        .map_err(|e| CaptureError::Internal(e.to_string()))?;
                    let work = work.clone();
                    let detection = run(move || {
                        let _permit = permit;
                        work.find(view, light)
                    })
                    .await?;
                    found.insert((view, light), detection);
                    started.advance();
                }
                // Until the end, so that no request sees the session half way.
                let lock = lock.lock_owned().await;
                if started.is_cancelled() {
                    return Ok(None);
                }
                let finishing = work.clone();
                run(move || finishing.finish(&found)).await?;
                Ok(Some(lock))
            }
            .await;
            if !matches!(result, Ok(Some(_))) {
                let _ = blocking(move || work.discard()).await;
            }
            match result {
                Ok(outcome) => {
                    info!(
                        "Capture session {id}: {} finding the lights again",
                        if outcome.is_some() {
                            "finished"
                        } else {
                            "cancelled"
                        }
                    );
                    // Before the lock.
                    drop(started);
                }
                Err(e) => {
                    warn!("Capture session {id}: finding the lights again failed: {e}");
                    started.fail(e.to_string());
                }
            }
            state.captures_changed();
        });
    }

    /// Stops finding the lights again, if that is going on. It may just have finished instead.
    pub async fn cancel_recalculation(
        &self,
        id: &SessionId,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        self.require_session(id).await?;
        self.recalculations.cancel(id).await;
        self.status(id).await
    }

    /// Computes the positions of the lights and makes them the active points. The session gives
    /// up the lights first, if it holds them. Nothing changes if the positions can't be computed.
    pub async fn apply(&self, id: &SessionId) -> Result<ReplacePointsResponse, CaptureError> {
        let request = self.begin(id).await?;
        self.require_no_other_active(id)?;
        // A session in use can't be archived either.
        self.require_changeable(id, &request.session)?;
        let (session, positions) = self.positions(id, request.session).await?;

        // Held until the end, so that no session can take the lights and nothing else can change
        // the animation or the points.
        let mut controller = self.controller.lock().await;
        self.require_no_other_active(id)?;
        self.release_lights(id).await;
        info!("Applying the result of capture session {id}");
        let source = PointsSource {
            session: id.to_string(),
            inputs_revision: positions.inputs_revision,
            positions_version: positions.positions_version,
            offset: session.offset,
        };
        Ok(replace_active_points(
            &mut controller,
            &self.points,
            &self.animations,
            &self.state,
            source,
            positions.for_animations(session.offset),
        )
        .await?)
    }

    async fn positions(
        &self,
        id: &SessionId,
        session: Session,
    ) -> Result<(Session, Positions), CaptureError> {
        let storage = self.storage.clone();
        let session_id = id.clone();
        run(move || {
            let positions = review::positions(&storage, &session_id, &session)?;
            Ok((session, positions))
        })
        .await
    }

    async fn describe(
        &self,
        id: SessionId,
        session: Session,
    ) -> Result<CaptureSessionStatus, CaptureError> {
        let storage = self.storage.clone();
        let session_id = id.clone();
        let in_use = self.points.source();
        let (session, views, outdated, usage) = run(move || {
            let views = review::view_statuses(&storage, &session_id, &session);
            let positions = review::stored_positions(&storage, &session_id, &session);
            let outdated = review::outdated(&session, positions.as_ref());
            let usage = review::usage(&session, positions.as_ref(), in_use.as_ref());
            Ok((session, views, outdated, usage))
        })
        .await?;
        // After reading the files, so that it is as fresh as possible.
        let lights = self.lights.status(&id);
        let pictures = session.has_pictures();
        let recalculation = self.recalculations.status(&id);
        Ok(CaptureSessionStatus {
            id: session.id,
            name: session.name,
            description: session.description,
            archived: session.archived,
            usage,
            offset: {
                let [x, y, z] = session.offset;
                CaptureOffset { x, y, z }
            },
            source: session.source,
            kind: session.kind,
            light_count: session.light_count,
            debug_images: session.debug_images,
            created_at: session.created_at,
            active: lights.active,
            lights_ready: lights.ready,
            light_error: lights.error,
            physical_endpoints: self.endpoint_count,
            current_view: session.current_view,
            views,
            outdated,
            pictures,
            recalculation,
        })
    }

    fn locks(&self) -> std::sync::MutexGuard<'_, HashMap<SessionId, Arc<tokio::sync::Mutex<()>>>> {
        // Only inserting and removing happens while locked.
        self.locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Waits for the earlier requests of a session.
    async fn lock(
        &self,
        id: &SessionId,
    ) -> Result<(OwnedMutexGuard<()>, RequestGuard), CaptureError> {
        // So that unknown IDs don't leave locks behind.
        self.require_session(id).await?;
        let lock = self.locks().entry(id.clone()).or_default().clone();
        let lock = lock.lock_owned().await;
        // It may have been deleted while waiting.
        self.require_session(id).await?;
        Ok((lock, self.lights.request(id)))
    }

    /// An active session whose files have been removed by other means gives up the lights, as no
    /// request could release them otherwise. Failing to access them is not taken for that.
    async fn require_session(&self, id: &SessionId) -> Result<(), CaptureError> {
        if self.storage.exists(id)? {
            Ok(())
        } else {
            self.release_lights(id).await;
            Err(CaptureError::NotFound("no such session".into()))
        }
    }

    /// Like [`Self::lock`], and reads the session.
    async fn begin(&self, id: &SessionId) -> Result<SessionRequest, CaptureError> {
        let (lock, guard) = self.lock(id).await?;
        let storage = self.storage.clone();
        let session_id = id.clone();
        let session = run(move || Ok(storage.load(&session_id)?)).await?;
        Ok(SessionRequest {
            lock,
            _guard: guard,
            session,
        })
    }

    async fn reserve(
        &self,
        controller: &rustmas_animator::Controller,
    ) -> Result<LightsReservation, CaptureError> {
        controller.reserve_lights().await.map_err(|e| match e {
            ControllerError::LightsReserved => CaptureError::Conflict(match self.lights.holder() {
                Some(holder) => format!("another capture session is active: {holder}"),
                None => "the lights are reserved".into(),
            }),
            ControllerError::RenderTaskStopped => CaptureError::LightsUnreachable(e.to_string()),
            e => CaptureError::Internal(e.to_string()),
        })
    }

    async fn release_lights(&self, id: &SessionId) {
        if let Some(reservation) = self.lights.take(id) {
            reservation.release().await;
            info!("Capture session {id} released the lights");
            self.state.captures_changed();
        }
    }

    fn require_active(&self, id: &SessionId) -> Result<(), CaptureError> {
        if self.lights.status(id).active {
            Ok(())
        } else {
            Err(inactive())
        }
    }

    fn require_inactive(&self, id: &SessionId) -> Result<(), CaptureError> {
        if self.lights.status(id).active {
            Err(CaptureError::Conflict(
                "the session holds the lights, release it first".into(),
            ))
        } else {
            Ok(())
        }
    }

    /// Whether anything but the archiving of a session can be changed now.
    fn require_changeable(&self, id: &SessionId, session: &Session) -> Result<(), CaptureError> {
        check_not_archived(session)?;
        self.require_no_recalculation(id)
    }

    fn require_no_recalculation(&self, id: &SessionId) -> Result<(), CaptureError> {
        if self.recalculations.is_running(id) {
            return Err(CaptureError::Conflict(
                "the session is being recalculated, wait for that or cancel it".into(),
            ));
        }
        Ok(())
    }

    fn require_unused(&self, id: &SessionId) -> Result<(), CaptureError> {
        match self.points.source() {
            Some(source) if source.session == id.as_str() => Err(CaptureError::Conflict(
                "the session is in use: apply another one first".into(),
            )),
            _ => Ok(()),
        }
    }

    fn require_no_other_active(&self, id: &SessionId) -> Result<(), CaptureError> {
        match self.lights.holder() {
            Some(holder) if holder != *id => Err(CaptureError::Conflict(format!(
                "another capture session is active: {holder}"
            ))),
            _ => Ok(()),
        }
    }

    /// Whether an upload for `step` of `view` can be accepted now.
    fn expect_upload(
        &self,
        id: &SessionId,
        session: &Session,
        view: CaptureView,
        attempt: Option<u32>,
        step: CaptureStep,
    ) -> Result<(), CaptureError> {
        self.require_active(id)?;
        let expected = current_step(session, view)?;
        check_attempt(session, view, attempt)?;
        if expected != step {
            return Err(CaptureError::Conflict(format!(
                "the expected step is {expected}, not {step}"
            )));
        }
        if !self.lights.status(id).ready {
            return Err(CaptureError::Conflict(
                "the lights are not ready, sync the view first".into(),
            ));
        }
        Ok(())
    }

    /// Whether a light of `view` can be skipped or retaken now, which needs no ready lights.
    /// Returns the number of the attempt.
    fn expect_light(
        &self,
        id: &SessionId,
        session: &Session,
        view: CaptureView,
        attempt: Option<u32>,
        index: usize,
        action: &str,
    ) -> Result<u32, CaptureError> {
        check_view(session, view)?;
        check_index(session, index)?;
        self.require_active(id)?;
        let expected = current_step(session, view)?;
        check_attempt(session, view, attempt)?;
        if !matches!(expected, CaptureStep::Light { index: i, .. } if i == index) {
            return Err(CaptureError::Conflict(format!(
                "cannot {action} light {index}, the expected step is {expected}"
            )));
        }
        latest_number(session, view)
    }

    async fn show(
        &self,
        id: &SessionId,
        frame: lightfx::Frame,
    ) -> Result<PendingShow, CaptureError> {
        self.lights.show(id, frame).await.ok_or_else(inactive)
    }

    /// Sets the lights for the step which follows an accepted upload, skip or retake. That has
    /// been saved, so a failure of the lights doesn't fail the request, but is reported in the
    /// answer.
    async fn advance(
        &self,
        id: &SessionId,
        lock: OwnedMutexGuard<()>,
        light_count: usize,
        attempt: u32,
        step: CaptureStep,
        detection: Option<CaptureDetection>,
    ) -> CaptureStepResponse {
        let outcome = match protocol::frame_for(step, light_count) {
            // Nothing to show once the view is complete.
            None => Ok(()),
            Some(frame) => match self.show(id, frame).await {
                Err(e) => Err(e.to_string()),
                Ok(pending) => {
                    drop(lock);
                    let generation = pending.generation;
                    match pending.wait().await {
                        Ok(()) if self.lights.mark_ready(generation) => Ok(()),
                        Ok(()) => Err(superseded().to_string()),
                        Err(e) => {
                            warn!("Capture session {id}: failed to set the lights: {e}");
                            self.lights.report_error(generation, &e);
                            Err(e.to_string())
                        }
                    }
                }
            },
        };
        CaptureStepResponse {
            attempt,
            step,
            lights_ready: outcome.is_ok(),
            light_error: outcome.err(),
            detection,
        }
    }

    async fn processing_permit(&self) -> Result<OwnedSemaphorePermit, CaptureError> {
        self.processing
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| CaptureError::Internal(e.to_string()))
    }
}

/// Runs blocking work on another thread.
async fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CaptureError> + Send + 'static,
) -> Result<T, CaptureError> {
    blocking(work).await.map_err(CaptureError::Internal)?
}

fn inactive() -> CaptureError {
    CaptureError::Conflict("the session is not active, activate it first".into())
}

fn superseded() -> CaptureError {
    CaptureError::Conflict("another request has changed the lights in the meantime".into())
}

fn lights_error(error: ShowError) -> CaptureError {
    match error {
        ShowError::Released | ShowError::Superseded => CaptureError::Conflict(error.to_string()),
        ShowError::NotConfirmed { .. } | ShowError::RenderTaskStopped => {
            CaptureError::LightsUnreachable(error.to_string())
        }
    }
}

/// Positions are about 1 away from the middle. Far larger numbers would lose the digits of those.
const MAX_OFFSET: f64 = 1000.0;

fn valid_name(name: String) -> Result<String, CaptureError> {
    let name = name.trim();
    if !(1..=MAX_CAPTURE_NAME_LENGTH).contains(&name.chars().count()) {
        return Err(CaptureError::InvalidInput(format!(
            "the name must have from 1 to {MAX_CAPTURE_NAME_LENGTH} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(CaptureError::InvalidInput(
            "the name must not have line breaks or other control characters".into(),
        ));
    }
    Ok(name.to_owned())
}

/// An empty description is none.
fn valid_description(description: String) -> Result<Option<String>, CaptureError> {
    let description = description.trim();
    if description.chars().count() > MAX_CAPTURE_DESCRIPTION_LENGTH {
        return Err(CaptureError::InvalidInput(format!(
            "the description must not have more than {MAX_CAPTURE_DESCRIPTION_LENGTH} characters"
        )));
    }
    Ok((!description.is_empty()).then(|| description.to_owned()))
}

fn check_not_archived(session: &Session) -> Result<(), CaptureError> {
    if session.archived {
        Err(CaptureError::Conflict(
            "the session is archived: unarchive it first".into(),
        ))
    } else {
        Ok(())
    }
}

/// Whether a session has views, or could have.
fn check_captured(session: &Session) -> Result<(), CaptureError> {
    match session.source {
        CaptureSource::Captured => Ok(()),
        CaptureSource::Imported => Err(CaptureError::Conflict(
            "the session is imported: it has positions, but no views".into(),
        )),
    }
}

fn check_view(session: &Session, view: CaptureView) -> Result<(), CaptureError> {
    check_captured(session)?;
    if session.kind.views().contains(&view) {
        Ok(())
    } else {
        Err(CaptureError::InvalidInput(format!(
            "this session has no {view} view"
        )))
    }
}

fn check_index(session: &Session, index: usize) -> Result<(), CaptureError> {
    if index < session.light_count {
        Ok(())
    } else {
        Err(CaptureError::InvalidInput(format!(
            "there is no light {index}, the session has {} lights",
            session.light_count
        )))
    }
}

/// The number of the latest attempt of a view.
fn latest_number(session: &Session, view: CaptureView) -> Result<u32, CaptureError> {
    session
        .latest(view)
        .map(|attempt| attempt.number)
        .ok_or_else(|| CaptureError::Conflict(format!("the {view} view has not been started")))
}

/// Whether the attempt which a client names, if it does, is the latest one of the view, so that
/// clients which share a session don't mix their attempts.
fn check_attempt(
    session: &Session,
    view: CaptureView,
    attempt: Option<u32>,
) -> Result<(), CaptureError> {
    let latest = latest_number(session, view)?;
    match attempt {
        Some(attempt) if attempt != latest => Err(CaptureError::Conflict(format!(
            "attempt {attempt} of the {view} view isn't being captured, attempt {latest} is"
        ))),
        _ => Ok(()),
    }
}

/// The expected step of a view, which must be the current one.
fn current_step(session: &Session, view: CaptureView) -> Result<CaptureStep, CaptureError> {
    match session.current_view {
        Some(current) if current == view => session
            .latest(view)
            .map(|attempt| attempt.step)
            .ok_or_else(|| CaptureError::Conflict(format!("the {view} view has not been started"))),
        Some(current) => Err(CaptureError::Conflict(format!(
            "the current view is {current}, not {view}; start the {view} view to capture it"
        ))),
        None => Err(CaptureError::Conflict("no view has been started".into())),
    }
}
