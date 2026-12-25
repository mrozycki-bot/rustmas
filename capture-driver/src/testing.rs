//! The capture against a stand-in for the backend, which follows `webapi/CAPTURE_API.md`, and for
//! the camera and its operator. A "picture" says what the lights showed when it was taken, and
//! when and how that was, so that the backend can tell whether it is recorded against the right step
//! and whether the pictures of a light belong together. Time is simulated.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use tokio::{
    sync::watch,
    time::{Instant, sleep, sleep_until},
};
use webapi_model::capture::{
    AnimationReload, CaptureAttemptStatus, CaptureDetection, CaptureKind, CaptureLightDetection,
    CapturePicture, CaptureSessionList, CaptureSessionState, CaptureSessionStatus,
    CaptureSessionSummary, CaptureStep, CaptureStepResponse, CaptureView, CaptureViewDetections,
    CaptureViewStatus, CreateCaptureSessionRequest, ReplacePointsResponse,
};

use crate::{
    api::{ApiResult, Backend, PendingUpload},
    cancel::Cancel,
    capture::{Capture, Rig, Shot, Stop, successor},
    types::{Aim, Answer as UserAnswer, CameraInfo, Event, Options, Question},
};
use rustmas_webapi_client::capture::CaptureClientError;

pub const SETTLE: Duration = Duration::from_millis(100);
pub const SIZE: (i32, i32) = (1920, 1080);

/// What the lights show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lights {
    Animation,
    All,
    Off,
    Single(usize),
}

pub fn lights_for(step: CaptureStep) -> Lights {
    match step {
        CaptureStep::Light {
            picture: CapturePicture::Off,
            ..
        } => Lights::Off,
        CaptureStep::Light { index, .. } => Lights::Single(index),
        CaptureStep::Reference | CaptureStep::Complete => Lights::All,
    }
}

/// What goes wrong with a request.
#[derive(Debug, Clone)]
pub enum Fault {
    /// It is carried out, but the answer doesn't arrive.
    Lost,
    /// It doesn't arrive.
    Dropped,
    /// The backend refuses it with this status.
    Refused(u16),
    /// The backend restarts instead.
    Restart,
    /// The idle timeout runs out right before it.
    Expire,
    /// The user presses Ctrl-C while it is on its way.
    Cancel,
    /// Another client starts the view again right before it.
    Replaced,
    /// Another client starts a view right after it.
    Overtaken { view: CaptureView, lost: bool },
    /// The backend cannot be reached for this long, from this request on.
    Outage(Duration),
    /// It takes this long.
    Slow(Duration),
    /// Something else happens right before it.
    Before(fn(&mut World)),
    /// Something else happens, and the request doesn't arrive.
    Instead(fn(&mut World)),
}

#[derive(Debug, Clone)]
pub struct Attempt {
    pub number: u32,
    pub step: CaptureStep,
    pub skipped: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub name: Option<String>,
    pub kind: CaptureKind,
    pub light_count: usize,
    pub views: BTreeMap<CaptureView, Vec<Attempt>>,
    pub current: Option<CaptureView>,
}

/// What the user does when asked.
pub type Answer = (&'static str, fn(&mut World));

/// When and how an off picture has been taken.
#[derive(Debug, Clone, Copy)]
pub struct Circumstances {
    pub taken: Instant,
    pub openings: usize,
    pub questions: usize,
}

pub struct World {
    pub sessions: BTreeMap<String, Session>,
    pub active: Option<String>,
    pub ready: bool,
    pub lights: Lights,
    pub lights_changed: Instant,
    pub physical_endpoints: usize,
    /// No frame reaches the lights.
    pub controller_down: bool,
    /// Frames which never reach the lights.
    pub broken_frames: Vec<Lights>,
    /// Faults of requests, by name and number of the request of that name.
    pub faults: HashMap<(&'static str, usize), Fault>,
    pub calls: HashMap<&'static str, usize>,
    pub unreachable_until: Option<Instant>,
    /// Accepted uploads: view, attempt and step. Retaken pictures are taken out again.
    pub accepted: Vec<(CaptureView, u32, CaptureStep)>,
    /// Retaken lights: view, attempt and light.
    pub retakes: Vec<(CaptureView, u32, usize)>,
    /// The names of the requests, in order.
    pub log: Vec<&'static str>,
    /// How the stored off pictures have been taken.
    pub offs: HashMap<(CaptureView, u32, usize), Circumstances>,
    /// How the last picture was taken.
    pub shot: Option<Circumstances>,
    /// The last step answer which has arrived said that the lights aren't ready.
    pub told_not_ready: bool,
    /// Pictures which were recorded against something they don't show, taken too early, or
    /// compared with one they don't belong with, and other things which must not happen.
    pub violations: Vec<String>,
    pub interrupt: watch::Sender<bool>,
    pub answers: VecDeque<Answer>,
    /// Once the answers are used up, the user stays silent instead of closing standard input.
    pub silent: bool,
    pub questions: usize,
    /// Failures of the camera, one for each picture taken from now on.
    pub camera_failures: VecDeque<bool>,
    /// How long taking each picture from now on takes.
    pub shot_delays: VecDeque<Duration>,
    pub camera_openings: usize,
    /// Openings which fail, after the first one.
    pub open_failures: usize,
    /// The size of the frames of the camera.
    pub camera_size: (i32, i32),
    /// Sizes which the camera has after the next openings.
    pub sizes_after_opening: VecDeque<(i32, i32)>,
    /// Sizes of the frames of the next pictures, if they differ.
    pub frame_sizes: VecDeque<(i32, i32)>,
    pub pictures: usize,
    pub previews: usize,
    /// How long the user takes to confirm a preview.
    pub preview_takes: Duration,
    pub on_preview: Option<fn(&mut World)>,
    /// What has been reported.
    pub events: Vec<Event>,
    /// What the user has been asked.
    pub asked: Vec<Question>,
    /// What the user has been asked to aim.
    pub aimed: Vec<Aim>,
    /// The views still to be redone when the capture ended.
    pub redo_pending: Vec<CaptureView>,
    /// Applies to the answer to the next on picture.
    pub after_on: Option<fn(&mut World, &mut CaptureStepResponse)>,
    /// Simulated backend processing time after `200 OK` headers are flushed on light uploads.
    pub processing_delay: Duration,
    /// If set, the next light upload flushes `200 OK` with `lights_ready: true` and then fails
    /// with this status when finishing its body.
    pub late_error: Option<u16>,
    pub applied: usize,
    pub output: PathBuf,
    /// What was in the output file when the result was applied.
    pub output_at_apply: Option<Vec<u8>>,
}

impl World {
    /// Counts a request and applies what is to go wrong with it. `Err` if it is not to be carried
    /// out, `Ok(true)` if its answer is to be lost.
    pub fn request(&mut self, name: &'static str, id: &str) -> ApiResult<bool> {
        self.log.push(name);
        let number = self.calls.entry(name).or_default();
        *number += 1;
        let fault = self.faults.remove(&(name, *number));
        assert!(self.calls[name] < 5000, "{name} is requested over and over");
        if let Some(until) = self.unreachable_until {
            if Instant::now() < until {
                return Err(no_answer());
            }
            self.unreachable_until = None;
        }
        match fault {
            None => Ok(false),
            Some(Fault::Lost) => Ok(true),
            Some(Fault::Dropped) => Err(no_answer()),
            Some(Fault::Refused(status)) => Err(refused(status, "injected")),
            Some(Fault::Restart) => {
                self.lose_lights();
                Err(no_answer())
            }
            Some(Fault::Expire) => {
                self.lose_lights();
                Ok(false)
            }
            Some(Fault::Cancel) => {
                let _ = self.interrupt.send(true);
                Ok(false)
            }
            Some(Fault::Replaced) => {
                let view = self.sessions[id].current.unwrap();
                self.start_elsewhere(id, view);
                Ok(false)
            }
            Some(Fault::Outage(duration)) => {
                self.unreachable_until = Some(Instant::now() + duration);
                self.lose_lights();
                Err(no_answer())
            }
            Some(Fault::Before(action)) => {
                action(self);
                Ok(false)
            }
            Some(Fault::Instead(action)) => {
                action(self);
                Err(no_answer())
            }
            Some(Fault::Overtaken { .. } | Fault::Slow(_)) => {
                unreachable!("handled around the request")
            }
        }
    }

    /// Another client starts a view.
    pub fn start_elsewhere(&mut self, id: &str, view: CaptureView) {
        let session = self.sessions.get_mut(id).unwrap();
        session.current = Some(view);
        let attempts = session.views.entry(view).or_default();
        attempts.push(new_attempt(attempts.len() as u32 + 1));
        self.ready = false;
    }

    pub fn lose_lights(&mut self) {
        self.active = None;
        self.ready = false;
        self.show_unchecked(Lights::Animation);
    }

    pub fn show_unchecked(&mut self, lights: Lights) {
        self.lights = lights;
        self.lights_changed = Instant::now();
    }

    pub fn show(&mut self, lights: Lights) -> Result<(), String> {
        if self.controller_down || self.broken_frames.contains(&lights) {
            return Err("the lights did not accept the frame".to_owned());
        }
        self.show_unchecked(lights);
        Ok(())
    }

    pub fn session(&mut self, id: &str) -> ApiResult<&mut Session> {
        self.sessions
            .get_mut(id)
            .ok_or_else(|| refused(404, "no such session"))
    }

    pub fn require_active(&self, id: &str) -> ApiResult<()> {
        if self.active.as_deref() == Some(id) {
            Ok(())
        } else {
            Err(refused(409, "the session is not active"))
        }
    }

    /// The latest attempt of the current view, which must be `view` and, for a change of it, have
    /// the number the client names.
    pub fn named(&mut self, id: &str, view: CaptureView, attempt: u32) -> ApiResult<&mut Attempt> {
        let latest = self.current(id, view)?;
        if latest.number == attempt {
            Ok(latest)
        } else {
            Err(refused(409, "another attempt is being captured"))
        }
    }

    pub fn describe(&mut self, id: &str) -> ApiResult<CaptureSessionStatus> {
        let active = self.active.as_deref() == Some(id);
        let ready = active && self.ready;
        let physical_endpoints = self.physical_endpoints;
        let session = self.session(id)?;
        let status = |attempt: &Attempt| CaptureAttemptStatus {
            attempt: attempt.number,
            step: attempt.step,
            detected: Some(match attempt.step {
                CaptureStep::Light { index, .. } => index - attempt.skipped.len().min(index),
                _ => session.light_count - attempt.skipped.len(),
            }),
            skipped: attempt.skipped.len(),
            rejected: 0,
            to_check: 0,
            outdated: false,
            pictures: true,
            problem: None,
        };
        Ok(CaptureSessionStatus {
            id: id.to_owned(),
            name: None,
            description: None,
            archived: false,
            usage: Default::default(),
            offset: Default::default(),
            source: Default::default(),
            kind: session.kind,
            light_count: session.light_count,
            debug_images: false,
            created_at: String::new(),
            active,
            lights_ready: ready,
            light_error: None,
            physical_endpoints,
            current_view: session.current,
            views: session
                .kind
                .views()
                .iter()
                .map(|&view| {
                    let attempts = session.views.get(&view);
                    CaptureViewStatus {
                        view,
                        latest: attempts.and_then(|a| a.last()).map(status),
                        completed: attempts
                            .and_then(|a| a.iter().rev().find(|a| a.step == CaptureStep::Complete))
                            .map(status),
                    }
                })
                .collect(),
            outdated: Default::default(),
            pictures: true,
            recalculation: None,
        })
    }

    /// The latest attempt of the current view, which must be `view`.
    pub fn current(&mut self, id: &str, view: CaptureView) -> ApiResult<&mut Attempt> {
        let session = self.session(id)?;
        if session.current != Some(view) {
            return Err(refused(409, "not the current view"));
        }
        Ok(session.views.get_mut(&view).unwrap().last_mut().unwrap())
    }

    /// Moves on to `step` and sets the lights for it.
    pub fn advance(
        &mut self,
        id: &str,
        view: CaptureView,
        step: CaptureStep,
        detection: Option<CaptureDetection>,
    ) -> CaptureStepResponse {
        let attempt = self.current(id, view).unwrap();
        attempt.step = step;
        let attempt = attempt.number;
        self.ready = false;
        let shown = if step == CaptureStep::Complete {
            Ok(())
        } else {
            self.show(lights_for(step))
        };
        self.ready = shown.is_ok();
        CaptureStepResponse {
            attempt,
            step,
            lights_ready: self.ready,
            light_error: shown.err(),
            detection,
        }
    }

    pub fn upload(
        &mut self,
        id: &str,
        view: CaptureView,
        step: CaptureStep,
        attempt: u32,
        bytes: &[u8],
    ) -> ApiResult<CaptureStepResponse> {
        self.require_active(id)?;
        let light_count = self.session(id)?.light_count;
        let expected = self.named(id, view, attempt)?.step;
        if expected != step {
            return Err(refused(409, "wrong step"));
        }
        if !self.ready {
            return Err(refused(409, "the lights are not ready"));
        }
        let picture = String::from_utf8_lossy(bytes).into_owned();
        if picture != format!("{:?}", lights_for(step)) {
            self.violations.push(format!(
                "a picture of {picture} was recorded for {step} of the {view} view"
            ));
        }
        if self.told_not_ready {
            self.violations.push(format!(
                "{step} was uploaded although the lights weren't ready"
            ));
        }
        self.accepted.push((view, attempt, step));
        let detection = match step {
            CaptureStep::Light {
                index,
                picture: CapturePicture::Off,
            } => {
                let shot = self.shot.expect("a picture has been taken");
                self.offs.insert((view, attempt, index), shot);
                None
            }
            CaptureStep::Light { index, .. } => {
                self.check_pair(view, attempt, index);
                Some(CaptureDetection {
                    index,
                    x: index,
                    y: 0,
                    confidence: 1.0,
                })
            }
            _ => None,
        };
        Ok(self.advance(id, view, successor(step, light_count), detection))
    }

    /// The on picture which has been taken last must belong with the stored off picture.
    pub fn check_pair(&mut self, view: CaptureView, attempt: u32, index: usize) {
        let on = self.shot.expect("a picture has been taken");
        let off = self.offs[&(view, attempt, index)];
        let problem = if on.openings != off.openings {
            "the camera has been opened in between"
        } else if on.questions != off.questions {
            "the user has been asked in between"
        } else if on.taken - off.taken > Duration::from_secs(61) {
            "too much time has passed in between"
        } else {
            return;
        };
        self.violations.push(format!(
            "the pictures of light {index} don't belong together: {problem}"
        ));
    }
}

pub fn new_attempt(number: u32) -> Attempt {
    Attempt {
        number,
        step: CaptureStep::Light {
            index: 0,
            picture: CapturePicture::Off,
        },
        skipped: BTreeSet::new(),
    }
}

pub fn no_answer() -> CaptureClientError {
    CaptureClientError::NoAnswer("connection refused".to_owned())
}

pub fn refused(status: u16, message: &str) -> CaptureClientError {
    CaptureClientError::Api {
        status,
        message: message.to_owned(),
        detail: None,
    }
}

#[derive(Clone)]
pub struct FakeBackend(pub Rc<RefCell<World>>);

impl FakeBackend {
    /// Carries out a request, subject to the faults planned for it.
    pub async fn call<T>(
        &self,
        name: &'static str,
        id: &str,
        carry_out: impl FnOnce(&mut World) -> ApiResult<T>,
    ) -> ApiResult<T> {
        let planned = {
            let world = self.0.borrow();
            let number = world.calls.get(name).copied().unwrap_or(0) + 1;
            world.faults.get(&(name, number)).cloned()
        };
        let mut overtaken = None;
        if let Some(fault @ (Fault::Slow(_) | Fault::Overtaken { .. })) = planned {
            {
                let mut world = self.0.borrow_mut();
                let number = world.calls.get(name).copied().unwrap_or(0) + 1;
                world.faults.remove(&(name, number));
            }
            match fault {
                Fault::Slow(duration) => {
                    // Counted at once, so that tests can tell that it is on its way.
                    let lost = self.0.borrow_mut().request(name, id)?;
                    sleep(duration).await;
                    let result = carry_out(&mut self.0.borrow_mut());
                    return if lost { Err(no_answer()) } else { result };
                }
                Fault::Overtaken { view, lost } => overtaken = Some((view, lost)),
                _ => unreachable!(),
            }
        }
        let mut world = self.0.borrow_mut();
        let mut lost = world.request(name, id)?;
        let result = carry_out(&mut world);
        if let Some((view, loses)) = overtaken {
            world.start_elsewhere(id, view);
            lost = loses;
        }
        if lost { Err(no_answer()) } else { result }
    }

    /// Like [`Self::call`], for requests which answer with a step.
    pub async fn step(
        &self,
        name: &'static str,
        id: &str,
        carry_out: impl FnOnce(&mut World) -> ApiResult<CaptureStepResponse>,
    ) -> ApiResult<CaptureStepResponse> {
        let result = self.call(name, id, carry_out).await;
        if let Ok(response) = &result {
            self.0.borrow_mut().told_not_ready =
                !response.lights_ready && response.step != CaptureStep::Complete;
        }
        result
    }
}

pub struct FakeUpload {
    lights_ready: bool,
    delay: Duration,
    result: ApiResult<CaptureStepResponse>,
}

impl PendingUpload for FakeUpload {
    fn lights_ready(&self) -> bool {
        self.lights_ready
    }

    async fn finish(self) -> ApiResult<CaptureStepResponse> {
        if !self.delay.is_zero() {
            sleep(self.delay).await;
        }
        self.result
    }
}

impl Backend for FakeBackend {
    type Upload = FakeUpload;

    async fn list_sessions(&self) -> ApiResult<CaptureSessionList> {
        self.call("list", "", |world| {
            Ok(CaptureSessionList {
                physical_endpoints: Some(world.physical_endpoints),
                available_space_bytes: None,
                sessions: world
                    .sessions
                    .iter()
                    .map(|(id, session)| CaptureSessionSummary {
                        id: id.clone(),
                        state: if world.active.as_ref() == Some(id) {
                            CaptureSessionState::Active
                        } else {
                            CaptureSessionState::Inactive
                        },
                        name: session.name.clone(),
                        description: None,
                        archived: false,
                        usage: Default::default(),
                        source: Default::default(),
                        kind: Some(session.kind),
                        light_count: Some(session.light_count),
                        created_at: None,
                        completed_views: session
                            .views
                            .iter()
                            .filter(|(_, attempts)| {
                                attempts.iter().any(|a| a.step == CaptureStep::Complete)
                            })
                            .map(|(&view, _)| view)
                            .collect(),
                        complete: false,
                        size_bytes: 0,
                        outdated: Default::default(),
                        pictures: true,
                        to_check: 0,
                        recalculation: None,
                        problem: None,
                    })
                    .collect(),
            })
        })
        .await
    }

    async fn create_session(
        &self,
        request: &CreateCaptureSessionRequest,
    ) -> ApiResult<CaptureSessionStatus> {
        self.call("create", "", |world| {
            if world.active.is_some() {
                return Err(refused(409, "another capture session is active"));
            }
            let id = format!("{}", world.sessions.len() + 1);
            world.sessions.insert(
                id.clone(),
                Session {
                    name: request.name.clone(),
                    kind: request.kind,
                    light_count: request.light_count,
                    views: BTreeMap::new(),
                    current: None,
                },
            );
            world.active = Some(id.clone());
            world.ready = false;
            world.describe(&id)
        })
        .await
    }

    async fn session_status(&self, id: &str) -> ApiResult<CaptureSessionStatus> {
        let result = self.call("status", id, |world| world.describe(id)).await;
        if result.as_ref().is_ok_and(|status| status.lights_ready) {
            self.0.borrow_mut().told_not_ready = false;
        }
        result
    }

    async fn activate_session(&self, id: &str) -> ApiResult<CaptureSessionStatus> {
        self.call("activate", id, |world| {
            world.session(id)?;
            if world.active.as_deref().is_some_and(|active| active != id) {
                return Err(refused(409, "another capture session is active"));
            }
            world.active = Some(id.to_owned());
            world.ready = false;
            world.describe(id)
        })
        .await
    }

    async fn release_session(&self, id: &str) -> ApiResult<()> {
        self.call("release", id, |world| {
            if world.active.as_deref() == Some(id) {
                world.lose_lights();
            }
            Ok(())
        })
        .await
    }

    async fn delete_session(&self, id: &str) -> ApiResult<()> {
        self.call("delete", id, |world| {
            world.session(id)?;
            world.sessions.remove(id);
            Ok(())
        })
        .await
    }

    async fn aim(&self, id: &str, _view: CaptureView) -> ApiResult<CaptureSessionStatus> {
        self.call("aim", id, |world| {
            world.require_active(id)?;
            world.ready = false;
            world.show(Lights::All).map_err(|e| refused(503, &e))?;
            world.describe(id)
        })
        .await
    }

    async fn start_view(&self, id: &str, view: CaptureView) -> ApiResult<CaptureStepResponse> {
        self.step("start", id, |world| {
            world.require_active(id)?;
            world.ready = false;
            let step = new_attempt(1).step;
            world.show(lights_for(step)).map_err(|e| refused(503, &e))?;
            let session = world.session(id)?;
            session.current = Some(view);
            let attempts = session.views.entry(view).or_default();
            let attempt = attempts.len() as u32 + 1;
            attempts.push(new_attempt(attempt));
            world.ready = true;
            Ok(CaptureStepResponse {
                attempt,
                step,
                lights_ready: true,
                light_error: None,
                detection: None,
            })
        })
        .await
    }

    async fn sync_view(&self, id: &str, view: CaptureView) -> ApiResult<CaptureStepResponse> {
        self.step("sync", id, |world| {
            world.require_active(id)?;
            let attempt = world.current(id, view)?;
            let (attempt, step) = (attempt.number, attempt.step);
            if step == CaptureStep::Complete {
                return Err(refused(409, "the view is complete"));
            }
            world.ready = false;
            world.show(lights_for(step)).map_err(|e| refused(503, &e))?;
            world.ready = true;
            Ok(CaptureStepResponse {
                attempt,
                step,
                lights_ready: true,
                light_error: None,
                detection: None,
            })
        })
        .await
    }

    async fn start_upload_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<FakeUpload> {
        let name = match picture {
            CapturePicture::Off => "off",
            CapturePicture::On => "on",
        };
        let (delay, late_error) = {
            let mut world = self.0.borrow_mut();
            (world.processing_delay, world.late_error.take())
        };
        if let Some(status) = late_error {
            let mut world = self.0.borrow_mut();
            world.log.push(name);
            *world.calls.entry(name).or_default() += 1;
            let light_count = world.session(id)?.light_count;
            let next = successor(CaptureStep::Light { index, picture }, light_count);
            let _ = world.show(lights_for(next));
            // Processing fails after switching lights, so lights are no longer ready for the
            // failed step.
            world.ready = false;
            return Ok(FakeUpload {
                lights_ready: true,
                delay,
                result: Err(refused(status, "processing failed after headers")),
            });
        }
        let response = self
            .step(name, id, |world| {
                let step = CaptureStep::Light { index, picture };
                let mut response = world.upload(id, view, step, attempt, &bytes)?;
                if picture == CapturePicture::On
                    && let Some(action) = world.after_on.take()
                {
                    action(world, &mut response);
                }
                Ok(response)
            })
            .await?;
        Ok(FakeUpload {
            lights_ready: response.lights_ready,
            delay,
            result: Ok(response),
        })
    }

    async fn skip_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: u32,
    ) -> ApiResult<CaptureStepResponse> {
        self.step("skip", id, |world| {
            world.require_active(id)?;
            let light_count = world.session(id)?.light_count;
            let attempt = world.named(id, view, attempt)?;
            if !matches!(attempt.step, CaptureStep::Light { index: i, .. } if i == index) {
                return Err(refused(409, "cannot skip that light"));
            }
            attempt.skipped.insert(index);
            let step = successor(attempt.step_of_on(index), light_count);
            Ok(world.advance(id, view, step, None))
        })
        .await
    }

    async fn retake_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        attempt: u32,
    ) -> ApiResult<CaptureStepResponse> {
        self.step("retake", id, |world| {
            world.require_active(id)?;
            let expected = world.named(id, view, attempt)?.step;
            if !matches!(expected, CaptureStep::Light { index: i, .. } if i == index) {
                return Err(refused(409, "cannot retake that light"));
            }
            let off = CaptureStep::Light {
                index,
                picture: CapturePicture::Off,
            };
            world
                .accepted
                .retain(|&accepted| accepted != (view, attempt, off));
            world.retakes.push((view, attempt, index));
            Ok(world.advance(id, view, off, None))
        })
        .await
    }

    async fn upload_reference(
        &self,
        id: &str,
        view: CaptureView,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<CaptureStepResponse> {
        self.step("reference", id, |world| {
            world.upload(id, view, CaptureStep::Reference, attempt, &bytes)
        })
        .await
    }

    async fn detections(&self, id: &str, view: CaptureView) -> ApiResult<CaptureViewDetections> {
        self.call("detections", id, |world| {
            let session = world.session(id)?;
            let attempt = session.views[&view].last().unwrap();
            Ok(CaptureViewDetections {
                attempt: attempt.number,
                width: 1,
                height: 1,
                detections: (0..session.light_count)
                    .map(|index| CaptureLightDetection {
                        index,
                        x: 0,
                        y: 0,
                        confidence: 0.0,
                        detected: false,
                        skipped: attempt.skipped.contains(&index),
                        rejected: false,
                        to_check: false,
                    })
                    .collect(),
                trunk: None,
            })
        })
        .await
    }

    async fn result_csv(&self, id: &str) -> ApiResult<Vec<u8>> {
        self.call("result", id, |world| {
            let session = world.session(id)?;
            let complete = session.kind.views().iter().all(|view| {
                session
                    .views
                    .get(view)
                    .is_some_and(|a| a.iter().any(|a| a.step == CaptureStep::Complete))
            });
            if complete {
                Ok(b"1,2,3\n".to_vec())
            } else {
                Err(refused(422, "missing completed views"))
            }
        })
        .await
    }

    async fn apply_session(&self, id: &str) -> ApiResult<ReplacePointsResponse> {
        self.call("apply", id, |world| {
            world.lose_lights();
            world.applied += 1;
            world.output_at_apply = std::fs::read(&world.output).ok();
            Ok(replaced(3))
        })
        .await
    }
}

impl Attempt {
    /// The on step of a light, whichever of its steps is expected.
    pub fn step_of_on(&self, index: usize) -> CaptureStep {
        CaptureStep::Light {
            index,
            picture: CapturePicture::On,
        }
    }
}

pub fn replaced(point_count: usize) -> ReplacePointsResponse {
    ReplacePointsResponse {
        point_count,
        animation: AnimationReload::NoAnimation,
    }
}

pub struct FakeRig(pub Rc<RefCell<World>>);

impl Rig for FakeRig {
    async fn open_camera(&mut self) -> Result<CameraInfo, String> {
        let mut world = self.0.borrow_mut();
        world.camera_openings += 1;
        assert!(
            world.camera_openings < 100,
            "the camera is opened over and over"
        );
        if world.camera_openings > 1 {
            if world.open_failures > 0 {
                world.open_failures -= 1;
                return Err("cannot open the camera".to_owned());
            }
            if let Some(size) = world.sizes_after_opening.pop_front() {
                world.camera_size = size;
            }
        } else if world.open_failures == usize::MAX {
            return Err("cannot open the camera".to_owned());
        }
        Ok(CameraInfo {
            description: "camera".to_owned(),
            size: world.camera_size,
        })
    }

    async fn take_picture(&mut self, not_before: Instant) -> Result<Shot, String> {
        sleep_until(not_before).await;
        let delay = self.0.borrow_mut().shot_delays.pop_front();
        if let Some(delay) = delay {
            sleep(delay).await;
        }
        let mut world = self.0.borrow_mut();
        world.pictures += 1;
        assert!(world.pictures < 5000, "pictures are taken over and over");
        if world.camera_failures.pop_front() == Some(true) {
            return Err("the camera delivers no frames".to_owned());
        }
        if world.ready && world.lights_changed.elapsed() < SETTLE {
            world
                .violations
                .push("a picture was taken before the lights had settled".to_owned());
        }
        world.shot = Some(Circumstances {
            taken: Instant::now(),
            openings: world.camera_openings,
            questions: world.questions,
        });
        let size = world.frame_sizes.pop_front().unwrap_or(world.camera_size);
        Ok(Shot {
            picture: format!("{:?}", world.lights).into_bytes(),
            size,
        })
    }

    async fn aim(&mut self, request: Aim) -> Result<(), String> {
        {
            let mut world = self.0.borrow_mut();
            world.aimed.push(request);
            if world.active.is_some() && world.lights != Lights::All && !world.controller_down {
                let lights = world.lights;
                world
                    .violations
                    .push(format!("the preview shows {lights:?}"));
            }
        }
        let takes = self.0.borrow().preview_takes;
        sleep(takes).await;
        {
            let mut world = self.0.borrow_mut();
            world.previews += 1;
            assert!(world.previews < 50, "the preview is shown over and over");
            if let Some(action) = world.on_preview.take() {
                action(&mut world);
            }
        }
        // So that cancelling during the preview is noticed here.
        sleep(Duration::from_millis(10)).await;
        Ok(())
    }

    async fn ask(&mut self, question: Question) -> Result<UserAnswer, String> {
        self.0.borrow_mut().asked.push(question);
        // People take their time, and the idle timeout may run out meanwhile.
        sleep(Duration::from_secs(1)).await;
        let answer = {
            let mut world = self.0.borrow_mut();
            world.questions += 1;
            assert!(world.questions < 20, "the user is asked over and over");
            world.answers.pop_front()
        };
        match answer {
            Some((line, action)) => {
                action(&mut self.0.borrow_mut());
                Ok(if line.eq_ignore_ascii_case("s") {
                    UserAnswer::Skip
                } else {
                    UserAnswer::Continue
                })
            }
            None if self.0.borrow().silent => std::future::pending().await,
            None => Err("cannot wait for an answer, as standard input is closed".to_owned()),
        }
    }

    fn report(&mut self, event: Event) {
        self.0.borrow_mut().events.push(event);
    }
}

/// A session which something else has made, and may have started to capture.
pub fn foreign_session(world: &mut World, id: &str, step: Option<CaptureStep>) {
    let views = step
        .map(|step| {
            let attempt = Attempt {
                step,
                ..new_attempt(1)
            };
            BTreeMap::from([(CaptureView::Front, vec![attempt])])
        })
        .unwrap_or_default();
    world.sessions.insert(
        id.to_owned(),
        Session {
            name: None,
            kind: CaptureKind::TwoD,
            light_count: 2,
            current: step.map(|_| CaptureView::Front),
            views,
        },
    );
}

/// Waits until something is the case, but not forever.
pub async fn when(world: &Rc<RefCell<World>>, condition: impl Fn(&World) -> bool) {
    for _ in 0..1_000_000 {
        if condition(&world.borrow()) {
            return;
        }
        sleep(Duration::from_millis(1)).await;
    }
    panic!("the condition did not become true");
}

pub struct Test {
    pub world: Rc<RefCell<World>>,
    pub interrupt: Cancel,
    pub options: Options,
}

impl Test {
    pub fn new(kind: CaptureKind, light_count: usize) -> Self {
        let (sender, interrupt) = Cancel::manual();
        let world = World {
            sessions: BTreeMap::new(),
            active: None,
            ready: false,
            lights: Lights::Animation,
            lights_changed: Instant::now(),
            physical_endpoints: 1,
            controller_down: false,
            broken_frames: Vec::new(),
            faults: HashMap::new(),
            calls: HashMap::new(),
            unreachable_until: None,
            accepted: Vec::new(),
            retakes: Vec::new(),
            log: Vec::new(),
            offs: HashMap::new(),
            shot: None,
            told_not_ready: false,
            violations: Vec::new(),
            interrupt: sender,
            answers: VecDeque::new(),
            silent: false,
            questions: 0,
            camera_failures: VecDeque::new(),
            shot_delays: VecDeque::new(),
            camera_openings: 0,
            open_failures: 0,
            camera_size: SIZE,
            sizes_after_opening: VecDeque::new(),
            frame_sizes: VecDeque::new(),
            pictures: 0,
            previews: 0,
            preview_takes: Duration::from_secs(60),
            on_preview: None,
            events: Vec::new(),
            asked: Vec::new(),
            aimed: Vec::new(),
            redo_pending: Vec::new(),
            after_on: None,
            processing_delay: Duration::ZERO,
            late_error: None,
            applied: 0,
            output: PathBuf::new(),
            output_at_apply: None,
        };
        Self {
            world: Rc::new(RefCell::new(world)),
            interrupt,
            options: Options {
                kind,
                name: None,
                light_count: Some(light_count),
                session: None,
                redo: Vec::new(),
                settle: SETTLE,
                debug_images: false,
            },
        }
    }

    pub fn fault(&self, request: &'static str, number: usize, fault: Fault) {
        self.world
            .borrow_mut()
            .faults
            .insert((request, number), fault);
    }

    pub fn world(&self) -> std::cell::RefMut<'_, World> {
        self.world.borrow_mut()
    }

    /// Captures, and returns the outcome with everything which has been reported.
    pub async fn run(&self) -> (Result<(), Stop>, String) {
        let mut capture = self.capture(FakeRig(self.world.clone()));
        let outcome = tokio::time::timeout(Duration::from_secs(24 * 60 * 60), capture.run())
            .await
            .expect("capturing ends")
            .map(drop);
        assert_eq!(capture.rig().0.borrow().violations, Vec::<String>::new());
        self.world.borrow_mut().redo_pending = capture.redo_pending().to_vec();
        let world = self.world.borrow();
        let said = world
            .events
            .iter()
            .map(|event| format!("{event:?}"))
            .chain(world.asked.iter().map(|question| format!("{question:?}")))
            .collect::<Vec<_>>()
            .join("\n");
        (outcome, said)
    }

    /// A capture with a rig of the frontend's own, which may wrap a [`FakeRig`].
    pub fn capture<R: Rig>(&self, rig: R) -> Capture<FakeBackend, R> {
        Capture::new(
            FakeBackend(self.world.clone()),
            rig,
            self.interrupt.clone(),
            self.options.clone(),
        )
    }

    /// Resumes session 1.
    pub fn resume(&mut self) {
        self.options.session = Some("1".to_owned());
        let _ = self.world().interrupt.send(false);
    }

    pub fn attempts(&self, view: CaptureView) -> Vec<Attempt> {
        self.world().sessions["1"]
            .views
            .get(&view)
            .cloned()
            .unwrap_or_default()
    }

    /// Everything went right: every view has one complete attempt per capture, and every light
    /// has both its pictures, in order.
    pub fn assert_complete(&self, attempts_per_view: usize) {
        let world = self.world.borrow();
        assert_eq!(world.violations, Vec::<String>::new());
        assert_eq!(world.active, None, "the lights are released");
        assert_eq!(world.sessions.len(), 1);
        let session = &world.sessions["1"];
        for &view in session.kind.views() {
            let attempts = &session.views[&view];
            assert_eq!(attempts.len(), attempts_per_view, "{view}");
            let last = attempts.last().unwrap();
            assert_eq!(last.step, CaptureStep::Complete, "{view}");
            let accepted: Vec<_> = world
                .accepted
                .iter()
                .filter(|(v, attempt, _)| *v == view && *attempt == last.number)
                .map(|(_, _, step)| *step)
                .collect();
            let expected: Vec<_> = (0..session.light_count)
                .flat_map(|index| {
                    [CapturePicture::Off, CapturePicture::On]
                        .map(|picture| CaptureStep::Light { index, picture })
                })
                .filter(|step| {
                    !matches!(step, CaptureStep::Light { index, picture: CapturePicture::On }
                        if last.skipped.contains(index))
                })
                .chain([CaptureStep::Reference])
                .collect();
            // The off picture of a skipped light may or may not have been taken.
            let without_skipped = |steps: &[CaptureStep]| -> Vec<CaptureStep> {
                steps
                    .iter()
                    .copied()
                    .filter(|step| {
                        !matches!(step, CaptureStep::Light { index, .. }
                            if last.skipped.contains(index))
                    })
                    .collect()
            };
            assert_eq!(
                without_skipped(&accepted),
                without_skipped(&expected),
                "{view}"
            );
        }
    }
}
