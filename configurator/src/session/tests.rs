//! The capture against a stand-in for the backend, which follows `webapi/CAPTURE_API.md`, and for
//! the camera and its operator. A "picture" says what the lights showed when it was taken, and
//! when and how that was, so that the backend can tell whether it is recorded against the right step
//! and whether the pictures of a light belong together. Time is simulated.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    path::PathBuf,
    rc::Rc,
};

use tokio::{sync::watch, time::sleep_until};
use webapi_model::capture::{
    AnimationReload, CaptureAttemptStatus, CaptureDetection, CaptureLightDetection,
    CaptureSessionList, CaptureSessionSummary, CaptureViewDetections, CenterPointsRequest,
    ReplacePointsResponse,
};

use webapi_model::capture::CaptureSessionState;

use super::*;
use crate::{
    commands::{center, delete_session},
    output::tests::TestDir,
};

const SETTLE: Duration = Duration::from_millis(100);
const SIZE: (i32, i32) = (1920, 1080);

/// What the lights show.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lights {
    Animation,
    All,
    Off,
    Single(usize),
}

fn lights_for(step: CaptureStep) -> Lights {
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
enum Fault {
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
    Interrupt,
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
struct Attempt {
    number: u32,
    step: CaptureStep,
    skipped: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
struct Session {
    kind: CaptureKind,
    light_count: usize,
    views: BTreeMap<CaptureView, Vec<Attempt>>,
    current: Option<CaptureView>,
}

/// What the user does when asked.
type Answer = (&'static str, fn(&mut World));

/// When and how an off picture has been taken.
#[derive(Debug, Clone, Copy)]
struct Circumstances {
    taken: Instant,
    openings: usize,
    questions: usize,
}

struct World {
    sessions: BTreeMap<String, Session>,
    active: Option<String>,
    ready: bool,
    lights: Lights,
    lights_changed: Instant,
    physical_endpoints: usize,
    /// No frame reaches the lights.
    controller_down: bool,
    /// Frames which never reach the lights.
    broken_frames: Vec<Lights>,
    /// Faults of requests, by name and number of the request of that name.
    faults: HashMap<(&'static str, usize), Fault>,
    calls: HashMap<&'static str, usize>,
    unreachable_until: Option<Instant>,
    /// Accepted uploads: view, attempt and step. Retaken pictures are taken out again.
    accepted: Vec<(CaptureView, u32, CaptureStep)>,
    /// Retaken lights: view, attempt and light.
    retakes: Vec<(CaptureView, u32, usize)>,
    /// The names of the requests, in order.
    log: Vec<&'static str>,
    /// How the stored off pictures have been taken.
    offs: HashMap<(CaptureView, u32, usize), Circumstances>,
    /// How the last picture was taken.
    shot: Option<Circumstances>,
    /// The last step answer which has arrived said that the lights aren't ready.
    told_not_ready: bool,
    /// Pictures which were recorded against something they don't show, taken too early, or
    /// compared with one they don't belong with, and other things which must not happen.
    violations: Vec<String>,
    interrupt: watch::Sender<bool>,
    answers: VecDeque<Answer>,
    /// Once the answers are used up, the user stays silent instead of closing standard input.
    silent: bool,
    questions: usize,
    /// Failures of the camera, one for each picture taken from now on.
    camera_failures: VecDeque<bool>,
    /// How long taking each picture from now on takes.
    shot_delays: VecDeque<Duration>,
    camera_openings: usize,
    /// Openings which fail, after the first one.
    open_failures: usize,
    /// The size of the frames of the camera.
    camera_size: (i32, i32),
    /// Sizes which the camera has after the next openings.
    sizes_after_opening: VecDeque<(i32, i32)>,
    /// Sizes of the frames of the next pictures, if they differ.
    frame_sizes: VecDeque<(i32, i32)>,
    pictures: usize,
    previews: usize,
    /// How long the user takes to confirm a preview.
    preview_takes: Duration,
    on_preview: Option<fn(&mut World)>,
    /// Whether input has been discarded since it was last read.
    input_discarded: bool,
    /// Applies to the answer to the next on picture.
    after_on: Option<fn(&mut World, &mut CaptureStepResponse)>,
    applied: usize,
    output: PathBuf,
    /// What was in the output file when the result was applied.
    output_at_apply: Option<Vec<u8>>,
    /// The active points.
    points: Vec<(f32, f32, f32)>,
}

impl World {
    /// Counts a request and applies what is to go wrong with it. `Err` if it is not to be carried
    /// out, `Ok(true)` if its answer is to be lost.
    fn request(&mut self, name: &'static str, id: &str) -> ApiResult<bool> {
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
            Some(Fault::Interrupt) => {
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
    fn start_elsewhere(&mut self, id: &str, view: CaptureView) {
        let session = self.sessions.get_mut(id).unwrap();
        session.current = Some(view);
        let attempts = session.views.entry(view).or_default();
        attempts.push(new_attempt(attempts.len() as u32 + 1));
        self.ready = false;
    }

    fn lose_lights(&mut self) {
        self.active = None;
        self.ready = false;
        self.show_unchecked(Lights::Animation);
    }

    fn show_unchecked(&mut self, lights: Lights) {
        self.lights = lights;
        self.lights_changed = Instant::now();
    }

    fn show(&mut self, lights: Lights) -> Result<(), String> {
        if self.controller_down || self.broken_frames.contains(&lights) {
            return Err("the lights did not accept the frame".to_owned());
        }
        self.show_unchecked(lights);
        Ok(())
    }

    fn session(&mut self, id: &str) -> ApiResult<&mut Session> {
        self.sessions
            .get_mut(id)
            .ok_or_else(|| refused(404, "no such session"))
    }

    fn require_active(&self, id: &str) -> ApiResult<()> {
        if self.active.as_deref() == Some(id) {
            Ok(())
        } else {
            Err(refused(409, "the session is not active"))
        }
    }

    /// The latest attempt of the current view, which must be `view` and, for a change of it, have
    /// the number the client names.
    fn named(&mut self, id: &str, view: CaptureView, attempt: u32) -> ApiResult<&mut Attempt> {
        let latest = self.current(id, view)?;
        if latest.number == attempt {
            Ok(latest)
        } else {
            Err(refused(409, "another attempt is being captured"))
        }
    }

    fn describe(&mut self, id: &str) -> ApiResult<CaptureSessionStatus> {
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
            problem: None,
        };
        Ok(CaptureSessionStatus {
            id: id.to_owned(),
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
        })
    }

    /// The latest attempt of the current view, which must be `view`.
    fn current(&mut self, id: &str, view: CaptureView) -> ApiResult<&mut Attempt> {
        let session = self.session(id)?;
        if session.current != Some(view) {
            return Err(refused(409, "not the current view"));
        }
        Ok(session.views.get_mut(&view).unwrap().last_mut().unwrap())
    }

    /// Moves on to `step` and sets the lights for it.
    fn advance(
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

    fn upload(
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
    fn check_pair(&mut self, view: CaptureView, attempt: u32, index: usize) {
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

fn new_attempt(number: u32) -> Attempt {
    Attempt {
        number,
        step: CaptureStep::Light {
            index: 0,
            picture: CapturePicture::Off,
        },
        skipped: BTreeSet::new(),
    }
}

fn no_answer() -> CaptureClientError {
    CaptureClientError::NoAnswer("connection refused".to_owned())
}

fn refused(status: u16, message: &str) -> CaptureClientError {
    CaptureClientError::Api {
        status,
        message: message.to_owned(),
    }
}

#[derive(Clone)]
struct FakeBackend(Rc<RefCell<World>>);

impl FakeBackend {
    /// Carries out a request, subject to the faults planned for it.
    async fn call<T>(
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
    async fn step(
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

impl Backend for FakeBackend {
    async fn list_sessions(&self) -> ApiResult<CaptureSessionList> {
        self.call("list", "", |world| {
            Ok(CaptureSessionList {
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

    async fn upload_light(
        &self,
        id: &str,
        view: CaptureView,
        index: usize,
        picture: CapturePicture,
        attempt: u32,
        bytes: Vec<u8>,
    ) -> ApiResult<CaptureStepResponse> {
        let name = match picture {
            CapturePicture::Off => "off",
            CapturePicture::On => "on",
        };
        self.step(name, id, |world| {
            let step = CaptureStep::Light { index, picture };
            let mut response = world.upload(id, view, step, attempt, &bytes)?;
            if picture == CapturePicture::On
                && let Some(action) = world.after_on.take()
            {
                action(world, &mut response);
            }
            Ok(response)
        })
        .await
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
                    })
                    .collect(),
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

    async fn center_points(
        &self,
        offset: &CenterPointsRequest,
    ) -> ApiResult<ReplacePointsResponse> {
        self.call("center", "", |world| {
            for point in &mut world.points {
                point.0 -= offset.x as f32;
                point.1 -= offset.y as f32;
                point.2 -= offset.z as f32;
            }
            Ok(replaced(world.points.len()))
        })
        .await
    }

    async fn active_points(&self) -> ApiResult<Vec<(f32, f32, f32)>> {
        self.call("points", "", |world| Ok(world.points.clone()))
            .await
    }
}

impl Attempt {
    /// The on step of a light, whichever of its steps is expected.
    fn step_of_on(&self, index: usize) -> CaptureStep {
        CaptureStep::Light {
            index,
            picture: CapturePicture::On,
        }
    }
}

fn replaced(point_count: usize) -> ReplacePointsResponse {
    ReplacePointsResponse {
        point_count,
        backup: "backup.csv".to_owned(),
        animation: AnimationReload::NoAnimation,
    }
}

struct FakeRig(Rc<RefCell<World>>);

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

    async fn preview(&mut self) -> Result<(), String> {
        {
            let mut world = self.0.borrow_mut();
            if !std::mem::take(&mut world.input_discarded) {
                world
                    .violations
                    .push("earlier input could end the preview".to_owned());
            }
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
        // So that Ctrl-C during the preview is noticed here.
        sleep(Duration::from_millis(10)).await;
        Ok(())
    }

    fn discard_input(&mut self) {
        self.0.borrow_mut().input_discarded = true;
    }

    async fn read_line(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.0.borrow_mut().input_discarded) {
            self.0
                .borrow_mut()
                .violations
                .push("earlier input could answer a question".to_owned());
        }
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
                Some(line.to_owned())
            }
            None if self.0.borrow().silent => std::future::pending().await,
            None => None,
        }
    }
}

/// Waits until something is the case, but not forever.
async fn when(world: &Rc<RefCell<World>>, condition: impl Fn(&World) -> bool) {
    for _ in 0..1_000_000 {
        if condition(&world.borrow()) {
            return;
        }
        sleep(Duration::from_millis(1)).await;
    }
    panic!("the condition did not become true");
}

struct Test {
    world: Rc<RefCell<World>>,
    interrupt: Interrupt,
    options: Options,
    /// Where the output goes.
    dir: TestDir,
}

impl Test {
    fn new(kind: CaptureKind, light_count: usize) -> Self {
        let dir = TestDir::new();
        let output = dir.0.join("lights.csv");
        let (sender, interrupt) = Interrupt::manual();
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
            input_discarded: false,
            after_on: None,
            applied: 0,
            output: output.clone(),
            output_at_apply: None,
            points: vec![(0.5, 1.0, 0.0), (-1.0, -1.0, -1.0)],
        };
        Self {
            world: Rc::new(RefCell::new(world)),
            interrupt,
            dir,
            options: Options {
                kind,
                light_count: Some(light_count),
                session: None,
                redo: Vec::new(),
                output,
                apply: false,
                settle: SETTLE,
                debug_images: false,
                server: Url::parse(DEFAULT_SERVER).unwrap(),
            },
        }
    }

    fn fault(&self, request: &'static str, number: usize, fault: Fault) {
        self.world
            .borrow_mut()
            .faults
            .insert((request, number), fault);
    }

    fn world(&self) -> std::cell::RefMut<'_, World> {
        self.world.borrow_mut()
    }

    /// Captures, and returns the outcome with everything which has been said.
    async fn run(&self) -> (Result<(), Stop>, String) {
        let mut capture = Capture::new(
            FakeBackend(self.world.clone()),
            FakeRig(self.world.clone()),
            self.interrupt.clone(),
            self.options.clone(),
        );
        let outcome = tokio::time::timeout(Duration::from_secs(24 * 60 * 60), capture.run())
            .await
            .expect("capturing ends");
        assert_eq!(capture.rig().0.borrow().violations, Vec::<String>::new());
        (outcome, capture.ui.messages.join("\n"))
    }

    /// Resumes session 1.
    fn resume(&mut self) {
        self.options.session = Some("1".to_owned());
        let _ = self.world().interrupt.send(false);
    }

    fn attempts(&self, view: CaptureView) -> Vec<Attempt> {
        self.world().sessions["1"]
            .views
            .get(&view)
            .cloned()
            .unwrap_or_default()
    }

    /// Everything went right: every view has one complete attempt per capture, and every light
    /// has both its pictures, in order.
    fn assert_complete(&self, attempts_per_view: usize) {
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

#[tokio::test(start_paused = true)]
async fn a_3d_capture_goes_through_all_views() {
    let test = Test::new(CaptureKind::ThreeD, 3);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().previews, 4);
    assert_eq!(test.world().questions, 0);
    assert_eq!(std::fs::read(&test.options.output).unwrap(), b"1,2,3\n");
    assert_eq!(test.world().applied, 0);
    for view in ["front", "right", "back", "left"] {
        assert!(
            said.contains(&format!(
                "The {view} view is complete: 3 of 3 lights detected, 0 skipped"
            )),
            "{said}"
        );
    }
    assert!(said.contains("apply --session 1"), "{said}");
    assert!(!said.contains("Warning"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn lost_and_dropped_requests_never_move_a_picture_to_another_step() {
    for request in [
        "off",
        "on",
        "reference",
        "status",
        "activate",
        "aim",
        "start",
        "list",
        "release",
        "result",
    ] {
        for fault in [Fault::Lost, Fault::Dropped] {
            let test = Test::new(CaptureKind::TwoD, 3);
            test.fault(request, 1, fault.clone());
            if request == "status" {
                // Status requests of a capture without trouble are rare, so cause one.
                test.fault("off", 2, Fault::Lost);
            }

            let (outcome, said) = test.run().await;

            assert_eq!(outcome, Ok(()), "{request} {fault:?}: {said}");
            test.assert_complete(1);
            assert_eq!(test.world().questions, 0, "{request} {fault:?}: {said}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_restart_an_idle_timeout_and_refusals_continue_the_same_attempt() {
    for fault in [
        Fault::Restart,
        Fault::Expire,
        Fault::Refused(409),
        Fault::Refused(500),
        Fault::Refused(400),
        Fault::Outage(Duration::from_secs(20 * 60)),
    ] {
        for (request, number) in [("off", 2), ("on", 3), ("reference", 1)] {
            let test = Test::new(CaptureKind::TwoD, 4);
            test.fault(request, number, fault.clone());

            let (outcome, said) = test.run().await;

            assert_eq!(outcome, Ok(()), "{request} {fault:?}: {said}");
            test.assert_complete(1);
            assert_eq!(test.world().questions, 0, "{request} {fault:?}: {said}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_idle_timeout_may_run_out_during_the_preview() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().on_preview = Some(World::lose_lights);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    // Taken again before starting.
    assert_eq!(test.world().calls["start"], 1);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_start_uses_the_attempt_it_has_created() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("start", 1, Fault::Lost);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
}

#[tokio::test(start_paused = true)]
async fn an_earlier_unfinished_attempt_is_never_taken_for_a_new_one() {
    for fault in [Fault::Dropped, Fault::Refused(409), Fault::Restart] {
        let mut test = Test::new(CaptureKind::TwoD, 3);
        test.fault("on", 2, Fault::Interrupt);
        assert_eq!(test.run().await.0, Err(Stop::Interrupted));
        test.resume();
        test.fault("start", 2, fault.clone());

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{fault:?}: {said}");
        let attempts = test.attempts(CaptureView::Front);
        assert_eq!(attempts.len(), 2, "{fault:?}");
        assert_ne!(attempts[0].step, CaptureStep::Complete);
        assert_eq!(attempts[1].step, CaptureStep::Complete);
    }
}

#[tokio::test(start_paused = true)]
async fn an_attempt_replaced_by_another_client_is_started_again_after_asking() {
    let test = Test::new(CaptureKind::TwoD, 3);
    test.fault("on", 2, Fault::Replaced);
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.world().questions, 1);
    assert_eq!(test.world().previews, 2);
    let attempts = test.attempts(CaptureView::Front);
    assert_eq!(attempts.len(), 3);
    assert_eq!(attempts[2].step, CaptureStep::Complete);
}

#[tokio::test(start_paused = true)]
async fn a_light_whose_on_step_cannot_be_shown_is_skipped_after_three_attempts() {
    let test = Test::new(CaptureKind::TwoD, 3);
    test.world().broken_frames.push(Lights::Single(1));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls["sync"], 3);
    assert_eq!(test.world().calls["skip"], 1);
    assert_eq!(
        test.attempts(CaptureView::Front)[0].skipped,
        BTreeSet::from([1])
    );
    assert!(said.contains("2 of 3 lights detected, 1 skipped"), "{said}");
    assert!(
        said.contains("Skipped lights of the front view: 1."),
        "{said}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_light_which_works_on_the_third_attempt_is_not_skipped() {
    let test = Test::new(CaptureKind::TwoD, 2);
    // The upload of the off picture leaves the lights not ready.
    test.world().broken_frames.push(Lights::Single(0));
    test.fault("sync", 1, Fault::Refused(503));
    test.fault("sync", 2, Fault::Refused(503));
    let world = test.world.clone();
    let repair = async move {
        when(&world, |world| world.calls.get("sync") == Some(&2)).await;
        world.borrow_mut().broken_frames.clear();
    };

    let (_, (outcome, said)) = tokio::join!(repair, test.run());

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn an_unreachable_backend_does_not_count_against_a_light() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().broken_frames.push(Lights::Single(0));
    test.fault("sync", 1, Fault::Dropped);
    test.fault("sync", 2, Fault::Restart);
    test.fault("sync", 3, Fault::Dropped);
    let world = test.world.clone();
    let repair = async move {
        when(&world, |world| world.calls.get("sync") >= Some(&5)).await;
        world.borrow_mut().broken_frames.clear();
    };

    let (_, (outcome, said)) = tokio::join!(repair, test.run());

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn lights_which_cannot_be_set_for_other_steps_are_for_the_user_to_check() {
    for broken in [Lights::Off, Lights::All] {
        let test = Test::new(CaptureKind::TwoD, 2);
        // Aiming shows all lights too, so break them only after the preview.
        test.world().on_preview = Some(match broken {
            Lights::Off => |world: &mut World| world.broken_frames.push(Lights::Off),
            _ => |world: &mut World| world.broken_frames.push(Lights::All),
        });
        test.world()
            .answers
            .push_back(("", |world| world.broken_frames.clear()));

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{broken:?}: {said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 1, "{broken:?}: {said}");
        assert_eq!(test.world().calls.get("skip"), None);
        assert!(said.contains("check them"), "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn dead_lights_stop_the_capture_after_at_most_one_skip() {
    let test = Test::new(CaptureKind::TwoD, 5);
    test.fault("off", 2, Fault::Interrupt);
    // Interrupting is only a way to run something in the middle.
    assert_eq!(test.run().await.0, Err(Stop::Interrupted));
    let mut test = test;
    test.resume();
    let world = test.world.clone();
    let break_lights = async move {
        when(&world, |world| world.calls.get("off") == Some(&4)).await;
        world.borrow_mut().controller_down = true;
    };

    let (_, (outcome, said)) = tokio::join!(break_lights, test.run());

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{outcome:?}: {said}");
    };
    assert!(reason.contains("standard input is closed"), "{reason}");
    let attempts = test.attempts(CaptureView::Front);
    assert!(attempts[1].skipped.len() <= 1, "{said}");
    assert_eq!(test.world().active, None, "the lights are released");
    assert!(said.contains("capture2d --session 1"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn lights_which_are_down_from_the_start_are_reported() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().controller_down = true;

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
    assert!(said.contains("cannot be turned on"), "{said}");
    assert!(said.contains("--session 1"), "{said}");
    assert_eq!(test.world().active, None);
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_in_the_middle_releases_the_lights_and_the_session_can_be_resumed() {
    let mut test = Test::new(CaptureKind::ThreeD, 3);
    // In the middle of the second view.
    test.fault("on", 5, Fault::Interrupt);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None);
    assert!(said.contains("Session ID: 1"), "{said}");
    assert!(said.contains("capture --session 1`"), "{said}");
    assert!(!test.options.output.exists());

    test.resume();
    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert!(
        said.contains("The front view is complete already"),
        "{said}"
    );
    assert_eq!(test.attempts(CaptureView::Front).len(), 1);
    let right = test.attempts(CaptureView::Right);
    assert_eq!(right.len(), 2);
    assert_eq!(right[1].step, CaptureStep::Complete);
    assert_eq!(test.attempts(CaptureView::Left).len(), 1);
    assert_eq!(test.world().violations, Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_during_the_preview_releases_the_lights() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().on_preview = Some(|world| {
        let _ = world.interrupt.send(true);
    });

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None);
    assert_eq!(test.world().calls.get("start"), None);
    assert!(said.contains("Session ID: 1"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_while_waiting_for_an_answer_releases_the_lights() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().controller_down = true;
    test.world().silent = true;
    let world = test.world.clone();
    let press = async move {
        when(&world, |world| world.questions == 1).await;
        sleep(Duration::from_secs(5)).await;
        let _ = world.borrow().interrupt.send(true);
    };

    let (_, (outcome, said)) = tokio::join!(press, test.run());

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None);
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_while_the_backend_is_unreachable_stops() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("on", 1, Fault::Outage(Duration::from_secs(1_000_000)));
    let world = test.world.clone();
    let press = async move {
        sleep(Duration::from_secs(600)).await;
        let _ = world.borrow().interrupt.send(true);
    };

    let (_, (outcome, said)) = tokio::join!(press, test.run());

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert!(said.contains("Could not release the lights"), "{said}");
    assert!(said.contains("Still no answer"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn resuming_skips_complete_views_unless_they_are_to_be_redone() {
    let mut test = Test::new(CaptureKind::ThreeD, 2);
    assert_eq!(test.run().await.0, Ok(()));
    test.resume();
    let openings = test.world().camera_openings;

    // Nothing to capture: only the result.
    let (outcome, said) = test.run().await;
    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.world().camera_openings, openings);
    assert_eq!(test.world().previews, 4);

    test.options.redo = vec![CaptureView::Back, CaptureView::Left];
    // Stopped while redoing the first of the two.
    test.fault("on", 9, Fault::Interrupt);
    let (outcome, said) = test.run().await;
    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    // The one which hasn't been started is still to be asked for.
    assert!(said.contains("--session 1 --redo left`"), "{said}");

    test.resume();
    test.options.redo = vec![CaptureView::Left];
    let (outcome, said) = test.run().await;
    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("again was not finished"), "{said}");
    for (view, attempts) in [
        (CaptureView::Front, 1),
        (CaptureView::Right, 1),
        (CaptureView::Back, 3),
        (CaptureView::Left, 2),
    ] {
        let found = test.attempts(view);
        assert_eq!(found.len(), attempts, "{view}");
        assert_eq!(found.last().unwrap().step, CaptureStep::Complete, "{view}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_is_resumed_only_by_the_matching_command() {
    let mut test = Test::new(CaptureKind::TwoD, 2);
    assert_eq!(test.run().await.0, Ok(()));
    test.resume();
    let activations = test.world().calls["activate"];

    for change in [
        |options: &mut Options| options.kind = CaptureKind::ThreeD,
        |options: &mut Options| options.light_count = Some(3),
        |options: &mut Options| options.redo = vec![CaptureView::Back],
        |options: &mut Options| options.session = Some("9".to_owned()),
    ] {
        let before = test.options.clone();
        change(&mut test.options);

        let (outcome, said) = test.run().await;

        assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
        assert_eq!(test.world().calls["activate"], activations);
        test.options = before;
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_created_by_a_request_without_an_answer_is_used() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("create", 1, Fault::Lost);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert!(said.contains("although the answer got lost"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_during_a_create_whose_answer_is_lost_still_releases() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("create", 1, Fault::Lost);
    let world = test.world.clone();
    let press = async move {
        when(&world, |world| world.calls.get("create") == Some(&1)).await;
        let _ = world.borrow().interrupt.send(true);
    };

    let (_, (outcome, said)) = tokio::join!(press, test.run());

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None, "{said}");
    assert!(said.contains("Session ID: 1"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_session_created_before_a_restart_is_used_although_inactive() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("create", 1, Fault::Lost);
    test.fault("list", 2, Fault::Restart);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
}

#[tokio::test(start_paused = true)]
async fn another_active_session_prevents_creating_one() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().active = Some("7".to_owned());

    let (outcome, said) = test.run().await;

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{said}");
    };
    assert!(
        reason.contains("another capture session is active"),
        "{reason}"
    );
    assert_eq!(test.world().active.as_deref(), Some("7"));
}

#[tokio::test(start_paused = true)]
async fn camera_failures_are_retried_then_the_camera_is_reopened_and_confirmed() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // The fourth picture, the on picture of light 1, fails seven times.
    test.world().camera_failures = [false, false, false].into_iter().chain([true; 7]).collect();
    // Quickly, so that the off picture isn't old.
    test.world().preview_takes = Duration::from_secs(5);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    // At first, and after three failures twice.
    assert_eq!(test.world().camera_openings, 3);
    // The preview before the view, and after each reopening.
    assert_eq!(test.world().previews, 3);
    assert_eq!(test.world().questions, 0);
    // The off picture from before is not compared with.
    assert_eq!(test.world().retakes, [(CaptureView::Front, 1, 1)]);
    assert!(said.contains("may not be the same one"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_camera_reopened_before_any_off_picture_is_confirmed_too() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().camera_failures = [true; 3].into();

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().previews, 2);
    assert_eq!(test.world().retakes, []);
}

#[tokio::test(start_paused = true)]
async fn a_camera_which_cannot_be_opened_again_is_for_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().camera_failures = [false, true, true, true].into();
    test.world().open_failures = 3;
    test.world().answers.push_back(("", World::lose_lights));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
    assert_eq!(test.world().camera_openings, 5);
    assert_eq!(test.world().previews, 2);
}

#[tokio::test(start_paused = true)]
async fn another_picture_size_after_reopening_ends_the_attempt() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // The third picture fails, and another camera is found.
    test.world().camera_failures = [false, false, true, true, true].into();
    test.world().sizes_after_opening = [(1280, 720), SIZE].into();
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("now delivers 1280x720 pictures"), "{said}");
    assert!(said.contains("another camera"), "{said}");
    assert!(said.contains("--session 1"), "{said}");
    let attempts = test.attempts(CaptureView::Front);
    assert_eq!(attempts.len(), 2);
    assert_ne!(attempts[0].step, CaptureStep::Complete);
    assert_eq!(attempts[1].step, CaptureStep::Complete);
    // Nothing of the other camera was uploaded, and the camera was opened again after asking.
    assert_eq!(
        test.world()
            .accepted
            .iter()
            .filter(|(_, attempt, _)| *attempt == 1)
            .count(),
        2
    );
    assert_eq!(test.world().camera_openings, 3);
    assert_eq!(test.world().questions, 1);
}

#[tokio::test(start_paused = true)]
async fn another_picture_size_without_reopening_ends_the_attempt_too() {
    let test = Test::new(CaptureKind::TwoD, 3);
    test.world().frame_sizes = [SIZE, SIZE, (1080, 1920)].into();
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.attempts(CaptureView::Front).len(), 2);
    assert_eq!(
        test.world()
            .accepted
            .iter()
            .filter(|(_, attempt, _)| *attempt == 1)
            .count(),
        2
    );
}

#[tokio::test(start_paused = true)]
async fn pictures_of_a_light_which_are_too_far_apart_are_taken_again() {
    for (delay, retaken) in [(59, false), (61, true)] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.world().shot_delays = [Duration::ZERO, Duration::from_secs(delay)].into();

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        test.assert_complete(1);
        let expected: &[_] = if retaken {
            &[(CaptureView::Front, 1, 0)]
        } else {
            &[]
        };
        assert_eq!(test.world().retakes, expected, "{delay}: {said}");
        assert_eq!(test.world().questions, 0);
    }
}

#[tokio::test(start_paused = true)]
async fn an_outage_between_the_pictures_of_a_light_has_them_taken_again() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("on", 1, Fault::Outage(Duration::from_secs(120)));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().retakes, [(CaptureView::Front, 1, 0)]);
}

#[tokio::test(start_paused = true)]
async fn a_retake_without_an_answer_is_repeated() {
    for fault in [
        Fault::Lost,
        Fault::Dropped,
        Fault::Expire,
        Fault::Refused(409),
    ] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.world().shot_delays = [Duration::ZERO, Duration::from_secs(61)].into();
        test.fault("retake", 1, fault.clone());

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{fault:?}: {said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 0, "{fault:?}: {said}");
    }
}

#[tokio::test(start_paused = true)]
async fn pictures_which_are_always_too_far_apart_end_up_with_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    let slow = [Duration::ZERO, Duration::from_secs(61)];
    test.world().shot_delays = slow.repeat(4).into();
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
    assert_eq!(test.world().retakes.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn retaking_does_not_start_over_the_failures_to_turn_a_light_on() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().broken_frames.push(Lights::Single(0));
    // Works on the second sync, but by then more than a minute has passed.
    test.fault(
        "sync",
        2,
        Fault::Before(|world| world.broken_frames.clear()),
    );
    test.world().shot_delays = [Duration::ZERO, Duration::from_secs(61)].into();
    test.fault(
        "retake",
        1,
        Fault::Before(|world| world.broken_frames.push(Lights::Single(0))),
    );

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().retakes, [(CaptureView::Front, 1, 0)]);
    // One failure before it worked, and two more.
    assert_eq!(test.world().calls["sync"], 4, "{said}");
    assert_eq!(
        test.attempts(CaptureView::Front)[0].skipped,
        BTreeSet::from([0])
    );
}

#[tokio::test(start_paused = true)]
async fn every_light_has_its_own_attempts_to_be_turned_on() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world()
        .broken_frames
        .extend([Lights::Single(0), Lights::Single(1)]);
    // Both work on their third sync.
    test.fault(
        "sync",
        3,
        Fault::Before(|world| world.broken_frames.retain(|&f| f != Lights::Single(0))),
    );
    test.fault(
        "sync",
        6,
        Fault::Before(|world| world.broken_frames.clear()),
    );

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn failures_to_set_the_lights_are_forgotten_once_they_work() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for (off, syncs) in [(1, [1, 2]), (2, [4, 5])] {
        test.fault("off", off, Fault::Expire);
        for sync in syncs {
            test.fault("sync", sync, Fault::Refused(503));
        }
    }

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 0, "{said}");
}

#[tokio::test(start_paused = true)]
async fn failures_to_set_the_lights_are_forgotten_with_the_step() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("off", 1, Fault::Expire);
    test.fault("sync", 1, Fault::Refused(503));
    test.fault("sync", 2, Fault::Refused(503));
    // Everything from here on is learnt from the status.
    test.fault("sync", 3, Fault::Lost);
    test.fault("off", 2, Fault::Lost);
    test.fault("on", 1, Fault::Lost);
    test.fault("off", 3, Fault::Expire);
    test.fault("sync", 4, Fault::Refused(503));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 0, "{said}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_which_does_not_follow_has_the_state_read_again() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // Something else skips the next light.
    test.world().after_on = Some(|world, response| {
        let view = CaptureView::Front;
        let attempt = world.current("1", view).unwrap();
        attempt.skipped.insert(1);
        *response = world.advance(
            "1",
            view,
            CaptureStep::Light {
                index: 2,
                picture: CapturePicture::Off,
            },
            None,
        );
    });

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    let log = test.world().log.clone();
    let on = log.iter().position(|&request| request == "on").unwrap();
    assert_eq!(log[on + 1], "status", "{log:?}");
}

#[tokio::test(start_paused = true)]
async fn another_view_started_by_something_else_ends_the_attempt() {
    let test = Test::new(CaptureKind::ThreeD, 2);
    test.fault(
        "on",
        1,
        Fault::Before(|world| world.start_elsewhere("1", CaptureView::Back)),
    );
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("isn't being captured anymore"), "{said}");
    assert_eq!(test.world().questions, 1, "{said}");
    assert_eq!(test.attempts(CaptureView::Front).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_started_attempt_is_used_only_while_it_is_the_current_one() {
    for (view, lost) in [
        (CaptureView::Back, true),
        (CaptureView::Back, false),
        (CaptureView::Front, false),
    ] {
        let test = Test::new(CaptureKind::ThreeD, 2);
        test.fault("start", 1, Fault::Overtaken { view, lost });

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{view} {lost}: {said}");
        assert_eq!(test.world().questions, 0, "{view} {lost}: {said}");
        let front = test.attempts(CaptureView::Front);
        // Ours is the one started afterwards, never one which something else has started.
        let ours = front.len() as u32;
        let expected = if view == CaptureView::Front { 3 } else { 2 };
        assert_eq!(ours, expected, "{view} {lost}: {said}");
        assert!(
            test.world()
                .accepted
                .iter()
                .filter(|(v, ..)| *v == CaptureView::Front)
                .all(|(_, attempt, _)| *attempt == ours),
            "{view} {lost}: {said}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn conflicts_which_do_not_go_away_end_up_with_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=8 {
        test.fault("off", number, Fault::Refused(409));
    }
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1, "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_light_is_not_offered_for_skipping_when_the_backend_fails() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=3 {
        test.fault("on", number, Fault::Refused(500));
    }
    test.world().answers.push_back(("s", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert!(!said.contains("type s"), "{said}");
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn a_picture_which_is_too_large_is_for_the_user_and_the_attempt_goes_on() {
    for request in ["off", "on", "reference"] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.fault(request, 1, Fault::Refused(413));
        test.world().answers.push_back(("", |_| {}));

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{request}: {said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 1, "{request}: {said}");
        assert!(said.contains("client_max_body_size"), "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_on_its_way_is_waited_for_after_ctrl_c_but_not_forever() {
    for (takes, arrives) in [(10, true), (3600, false)] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.fault("off", 2, Fault::Slow(Duration::from_secs(takes)));
        let world = test.world.clone();
        let press = async move {
            when(&world, |world| world.calls.get("off") == Some(&2)).await;
            sleep(Duration::from_secs(1)).await;
            let _ = world.borrow().interrupt.send(true);
            Instant::now()
        };

        let (pressed, (outcome, said)) = tokio::join!(press, test.run());

        assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
        assert_eq!(test.world().active, None);
        assert!(pressed.elapsed() < Duration::from_secs(60));
        let offs = test
            .world()
            .accepted
            .iter()
            .filter(|(.., step)| {
                matches!(
                    step,
                    CaptureStep::Light {
                        picture: CapturePicture::Off,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(offs, if arrives { 2 } else { 1 }, "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_camera_which_cannot_be_opened_leaves_no_session_behind() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().open_failures = usize::MAX;

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
    assert!(test.world().sessions.is_empty());
    assert_eq!(test.world().calls.get("create"), None);
}

/// A session which something else has made, and may have started to capture.
fn foreign_session(world: &mut World, id: &str, step: Option<CaptureStep>) {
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
            kind: CaptureKind::TwoD,
            light_count: 2,
            current: step.map(|_| CaptureView::Front),
            views,
        },
    );
}

#[tokio::test(start_paused = true)]
async fn only_a_session_which_may_be_ours_is_adopted() {
    type Foreign = fn(&mut World);
    let appear: [(&str, Option<Foreign>); 3] = [
        ("there before", None),
        (
            "started",
            Some(|world| {
                let step = CaptureStep::Light {
                    index: 1,
                    picture: CapturePicture::Off,
                };
                foreign_session(world, "0", Some(step));
            }),
        ),
        (
            "complete",
            Some(|world| foreign_session(world, "0", Some(CaptureStep::Complete))),
        ),
    ];
    for (name, appears) in appear {
        let test = Test::new(CaptureKind::TwoD, 2);
        match appears {
            // Our request to create one doesn't arrive.
            None => {
                foreign_session(&mut test.world(), "0", None);
                test.fault("create", 1, Fault::Dropped);
            }
            Some(appears) => test.fault("create", 1, Fault::Instead(appears)),
        }

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{name}: {said}");
        assert!(!said.contains("answer got lost"), "{name}: {said}");
        assert!(said.contains("Session ID: 2"), "{name}: {said}");
        let world = test.world();
        assert_eq!(world.sessions.len(), 2);
        assert!(
            world.sessions["0"]
                .views
                .values()
                .all(|attempts| attempts.len() == 1),
            "{name}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_result_is_applied_before_the_output_is_written() {
    for existing in [None, Some("old\n")] {
        let mut test = Test::new(CaptureKind::TwoD, 2);
        test.options.apply = true;
        if let Some(content) = existing {
            std::fs::write(&test.options.output, content).unwrap();
        }

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        assert_eq!(
            test.world().output_at_apply,
            existing.map(|content| content.as_bytes().to_vec())
        );
        assert_eq!(std::fs::read(&test.options.output).unwrap(), b"1,2,3\n");
        let files = test.dir.files();
        match existing {
            None => assert_eq!(files, ["lights.csv"]),
            Some(content) => {
                assert_eq!(files.len(), 2, "{files:?}");
                let backup = test.dir.0.join(&files[0]);
                assert_eq!(std::fs::read_to_string(&backup).unwrap(), content);
                assert!(said.contains(&files[0]), "{said}");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn both_a_failure_to_apply_and_to_write_are_told() {
    let mut test = Test::new(CaptureKind::TwoD, 2);
    test.options.apply = true;
    test.fault("apply", 1, Fault::Refused(500));
    // The output turns into something which cannot be written.
    test.world().on_preview = Some(|world| std::fs::create_dir(&world.output).unwrap());

    let (outcome, said) = test.run().await;

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{said}");
    };
    assert!(reason.contains("cannot apply"), "{reason}");
    assert!(reason.contains("is a directory"), "{reason}");
}

#[tokio::test(start_paused = true)]
async fn centring_is_never_repeated() {
    let offset = CenterPointsRequest {
        x: 0.25,
        y: 0.0,
        z: 0.0,
    };
    for (fault, works) in [(Fault::Lost, true), (Fault::Dropped, false)] {
        let test = Test::new(CaptureKind::TwoD, 1);
        test.fault("center", 1, fault.clone());
        let backend = FakeBackend(test.world.clone());

        let outcome = center(&backend, &mut Ui::default(), offset).await;

        assert_eq!(outcome.is_ok(), works, "{fault:?}: {outcome:?}");
        assert_eq!(test.world().calls["center"], 1, "{fault:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn deleting_a_session_which_is_not_there_fails() {
    for (faults, works) in [
        (vec![(1, Fault::Refused(404))], false),
        // Gone with the first request, whose answer got lost.
        (vec![(1, Fault::Lost)], true),
    ] {
        let test = Test::new(CaptureKind::TwoD, 1);
        foreign_session(&mut test.world(), "1", None);
        for (number, fault) in faults {
            test.fault("delete", number, fault);
        }
        let backend = FakeBackend(test.world.clone());

        let outcome = delete_session(&backend, &mut Ui::default(), "1").await;

        assert_eq!(outcome.is_ok(), works, "{outcome:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_picture_which_keeps_being_refused_can_be_retried_or_its_light_skipped() {
    for (answer, skipped) in [("", false), ("s", true)] {
        let test = Test::new(CaptureKind::TwoD, 3);
        for number in 2..=4 {
            test.fault("on", number, Fault::Refused(422));
        }
        test.world().answers.push_back((answer, |_| {}));

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 1);
        let expected: BTreeSet<usize> = skipped.then_some(1).into_iter().collect();
        assert_eq!(test.attempts(CaptureView::Front)[0].skipped, expected);
        // The user may have changed something, so the off picture is taken again.
        let retakes: &[_] = if skipped {
            &[]
        } else {
            &[(CaptureView::Front, 1, 1)]
        };
        assert_eq!(test.world().retakes, retakes, "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_backend_which_keeps_failing_is_for_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=3 {
        test.fault("off", number, Fault::Refused(500));
    }
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
}

#[tokio::test(start_paused = true)]
async fn uploads_which_never_get_an_answer_end_up_with_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=10 {
        test.fault("off", number, Fault::Dropped);
    }
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
}

#[tokio::test(start_paused = true)]
async fn a_deleted_session_ends_the_capture() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("on", 1, Fault::Refused(404));

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
}

#[tokio::test(start_paused = true)]
async fn the_result_is_applied_when_asked_for() {
    let mut test = Test::new(CaptureKind::TwoD, 2);
    test.options.apply = true;
    test.fault("apply", 1, Fault::Lost);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.world().applied, 2);
    assert!(test.options.output.exists());
    assert!(said.contains("backup.csv"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn the_result_is_written_even_if_applying_fails() {
    let mut test = Test::new(CaptureKind::TwoD, 2);
    test.options.apply = true;
    test.fault("apply", 1, Fault::Refused(500));

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
    assert!(test.options.output.exists());
}

#[tokio::test(start_paused = true)]
async fn a_backend_without_light_endpoints_is_warned_about() {
    let test = Test::new(CaptureKind::TwoD, 1);
    test.world().physical_endpoints = 0;

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(
        said.matches("no physical light endpoints").count(),
        1,
        "{said}"
    );
}

#[test]
fn the_steps_follow_each_other() {
    let light = |index, picture| CaptureStep::Light { index, picture };
    assert_eq!(
        successor(light(0, CapturePicture::Off), 2),
        light(0, CapturePicture::On)
    );
    assert_eq!(
        successor(light(0, CapturePicture::On), 2),
        light(1, CapturePicture::Off)
    );
    assert_eq!(
        successor(light(1, CapturePicture::On), 2),
        CaptureStep::Reference
    );
    assert_eq!(successor(CaptureStep::Reference, 2), CaptureStep::Complete);
}
