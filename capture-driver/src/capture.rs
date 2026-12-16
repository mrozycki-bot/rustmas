//! Capturing a session, following the protocol in `webapi/CAPTURE_API.md`.
//!
//! The backend knows which step is expected. After anything unforeseen its status is read and the
//! capture continues from there, always with a new picture. Trouble which may pass is waited out;
//! where it takes someone to fix something, the user is asked. Giving up is for what cannot be
//! helped and for cancelling.
//!
//! The two pictures of a light are compared with each other, so they must belong together: if much
//! time has passed since the off picture, or something may have changed, both are taken anew. All
//! pictures of a view must come from the same camera in the same place: after the camera has been
//! opened again, the user confirms that by aiming it again.

mod requests;
mod setup;
mod steps;

use std::time::Duration;

use rustmas_webapi_client::capture::CaptureClientError;
use tokio::time::{Instant, sleep, timeout};
use webapi_model::capture::{
    CaptureKind, CapturePicture, CaptureSessionStatus, CaptureStep, CaptureStepResponse,
    CaptureView, CaptureViewStatus, CreateCaptureSessionRequest, MAX_CAPTURE_LIGHT_COUNT,
    ReplacePointsResponse,
};

use crate::{
    api::{ApiResult, Backend, Failure, SHORT_RETRIES, explain, failure, retry},
    cancel::Cancel,
    types::{
        Aim, AimReason, Answer, CameraInfo, DEFAULT_LIGHT_COUNT, Event, Options, Problem, Question,
    },
};

use self::requests::Outage;
#[cfg(any(test, feature = "testing"))]
pub(crate) use self::steps::successor;

/// Failures to set the lights for anything else before the user is asked to check them.
const LIGHT_ATTEMPTS: u32 = 3;
/// Failed or rejected requests in a row before the user is asked.
const REFUSALS_BEFORE_ASKING: u32 = 3;
/// Requests in a row which don't fit the state of the backend before the user is asked.
const CONFLICTS_BEFORE_ASKING: u32 = 8;
const RELEASE_ATTEMPTS: u32 = 3;
/// Failures to open the camera again before the user is asked.
const CAMERA_OPENINGS_BEFORE_ASKING: u32 = 3;
/// How long a request which is on its way is waited for after cancelling.
const PATIENCE_AFTER_CANCEL: Duration = Duration::from_secs(15);
const PAUSE: Duration = Duration::from_secs(1);

/// A picture taken by the camera.
#[derive(Debug, Clone)]
pub struct Shot {
    /// Ready for uploading.
    pub picture: Vec<u8>,
    /// Width and height of the frame it has been made from.
    pub size: (i32, i32),
}

/// The camera and the person operating it, so that tests can stand in for both.
pub trait Rig {
    /// Opens the camera, closing it first if it is open, and checks that it delivers pictures.
    async fn open_camera(&mut self) -> Result<CameraInfo, String>;
    /// A picture which the camera has delivered after `not_before`.
    async fn take_picture(&mut self, not_before: Instant) -> Result<Shot, String>;
    /// Lets the user aim the camera for a view, with all lights on; resolves when they confirm.
    /// Anything they did before is not an answer. Can be cancelled.
    async fn aim(&mut self, request: Aim) -> Result<(), String>;
    /// Puts a problem to the user. Stopping is done through [`Cancel`], not through an answer.
    /// `Err` if there can be no answer. Can be cancelled.
    async fn ask(&mut self, question: Question) -> Result<Answer, String>;
    /// Tells the user what is happening.
    fn report(&mut self, event: Event);
}

/// Why capturing has stopped.
#[derive(Debug, PartialEq)]
pub enum Stop {
    Interrupted,
    Failed(String),
}

enum ViewEnd {
    Complete,
    /// The attempt isn't being captured anymore.
    Lost(String),
    /// The camera delivers other pictures than before.
    CameraChanged(String),
}

/// A new attempt at a view.
struct Begun {
    attempt: u32,
    step: CaptureStep,
    ready: bool,
}

pub struct Capture<B, R> {
    api: B,
    rig: R,
    interrupt: Cancel,
    options: Options,
    /// The session, once it is known.
    session: Option<String>,
    /// Whether the session may hold the lights.
    may_hold_lights: bool,
    camera_open: bool,
    /// How often the camera has been opened again.
    camera_reopenings: u64,
    /// How often the user has been asked something.
    questions: u64,
    /// Views to capture again which haven't been started yet.
    redo_pending: Vec<CaptureView>,
    warned_about_endpoints: bool,
    outage: Outage,
}

impl<B: Backend, R: Rig> Capture<B, R> {
    pub fn new(api: B, rig: R, interrupt: Cancel, options: Options) -> Self {
        Self {
            api,
            rig,
            interrupt,
            redo_pending: options.redo.clone(),
            options,
            session: None,
            may_hold_lights: false,
            camera_open: false,
            camera_reopenings: 0,
            questions: 0,
            warned_about_endpoints: false,
            outage: Outage::default(),
        }
    }

    pub fn rig(&self) -> &R {
        &self.rig
    }

    pub fn rig_mut(&mut self) -> &mut R {
        &mut self.rig
    }

    /// The session, once it is known.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// Completed views to capture again which haven't been started yet.
    pub fn redo_pending(&self) -> &[CaptureView] {
        &self.redo_pending
    }

    /// Captures all views which need it and releases the lights. Returns the session ID. Neither
    /// fetches nor saves the result: see [`Capture::fetch_csv`] and [`Capture::apply`].
    pub async fn run(&mut self) -> Result<String, Stop> {
        let captured = self.capture().await;
        self.report(Event::ProgressEnd);
        self.release().await;
        captured?;
        Ok(self.id())
    }

    pub(crate) fn report(&mut self, event: Event) {
        self.rig.report(event);
    }

    async fn capture(&mut self) -> Result<(), Stop> {
        let status = self.prepare().await?;
        let id = status.id.clone();
        self.report(Event::Capturing {
            session: id,
            light_count: status.light_count,
        });
        self.check_endpoints(&status);

        let views = self.views_to_capture(&status);
        if !views.is_empty() && !self.camera_open {
            self.open_camera().await?;
        }
        for view in views {
            self.capture_view(view, status.light_count).await?;
        }
        Ok(())
    }

    fn id(&self) -> String {
        self.session.clone().expect("the session is known by now")
    }

    fn check_endpoints(&mut self, status: &CaptureSessionStatus) {
        if status.physical_endpoints > 0 {
            self.warned_about_endpoints = false;
        } else if !self.warned_about_endpoints {
            self.warned_about_endpoints = true;
            self.report(Event::NoPhysicalEndpoints);
        }
    }

    async fn open_camera(&mut self) -> Result<(), Stop> {
        self.check_interrupt()?;
        let opened = self.interrupt.guard(self.rig.open_camera()).await;
        match opened.ok_or(Stop::Interrupted)? {
            Ok(info) => {
                self.report(Event::Camera {
                    description: info.description,
                });
                self.camera_open = true;
                self.check_interrupt()
            }
            Err(reason) => Err(Stop::Failed(reason)),
        }
    }

    /// Opens the camera again, until that works.
    async fn reopen_camera(&mut self) -> Result<CameraInfo, Stop> {
        let mut failures = 0;
        loop {
            self.check_interrupt()?;
            self.report(Event::CameraReopening);
            self.camera_reopenings += 1;
            let opened = self.interrupt.guard(self.rig.open_camera()).await;
            match opened.ok_or(Stop::Interrupted)? {
                Ok(info) => {
                    self.report(Event::Camera {
                        description: info.description.clone(),
                    });
                    return Ok(info);
                }
                Err(reason) => {
                    self.report(Event::CameraTrouble {
                        reason: reason.clone(),
                    });
                    failures += 1;
                    if failures >= CAMERA_OPENINGS_BEFORE_ASKING {
                        failures = 0;
                        self.confirm(Problem::CameraCannotOpen { reason }).await?;
                    } else {
                        self.pause(PAUSE).await?;
                    }
                }
            }
        }
    }

    async fn capture_view(&mut self, view: CaptureView, light_count: usize) -> Result<(), Stop> {
        loop {
            self.activate().await?;
            self.aim(view).await?;
            self.position_camera(view, AimReason::Position).await?;
            let begun = self.start(view).await?;
            self.report(Event::ViewStarted {
                view,
                attempt: begun.attempt,
            });
            self.redo_pending.retain(|&pending| pending != view);
            match self.capture_steps(view, light_count, begun).await? {
                ViewEnd::Complete => break,
                ViewEnd::Lost(reason) => {
                    self.confirm(Problem::ViewLost { view, reason }).await?;
                }
                ViewEnd::CameraChanged(reason) => {
                    self.confirm(Problem::CameraChanged { view, reason })
                        .await?;
                    // The right one may be back.
                    self.reopen_camera().await?;
                }
            }
        }
        self.report(Event::ProgressEnd);
        self.summarize(view).await
    }

    /// Takes the lights for the session, which leaves them not ready.
    async fn activate(&mut self) -> Result<CaptureSessionStatus, Stop> {
        let id = self.id();
        loop {
            self.may_hold_lights = true;
            let result = self
                .answered(async |api: &B| api.activate_session(&id).await)
                .await?;
            match result {
                Ok(status) => {
                    self.check_endpoints(&status);
                    return Ok(status);
                }
                Err(error) if failure(&error) == Failure::Refused(409) => {
                    self.confirm(Problem::LightsBusy {
                        error: error.to_string(),
                    })
                    .await?;
                }
                Err(error) => return Err(cannot("activate the session", &error)),
            }
        }
    }

    /// The status of the session, which is made active if it isn't.
    async fn current_status(&mut self) -> Result<CaptureSessionStatus, Stop> {
        let status = self.read_status().await?;
        if status.active {
            Ok(status)
        } else {
            self.activate().await
        }
    }

    async fn read_status(&mut self) -> Result<CaptureSessionStatus, Stop> {
        let id = self.id();
        self.answered(async |api: &B| api.session_status(&id).await)
            .await?
            .map_err(|error| cannot("read the session", &error))
    }

    /// Turns all lights on, for positioning the camera.
    async fn aim(&mut self, view: CaptureView) -> Result<(), Stop> {
        let id = self.id();
        let mut light_failures = 0;
        let mut conflicts = 0;
        loop {
            let result = self
                .answered(async |api: &B| api.aim(&id, view).await)
                .await?;
            let Err(error) = result else {
                return Ok(());
            };
            match failure(&error) {
                Failure::Refused(503) => {
                    light_failures += 1;
                    if light_failures >= LIGHT_ATTEMPTS {
                        light_failures = 0;
                        self.confirm(Problem::LightsCannotTurnOn {
                            error: error.to_string(),
                        })
                        .await?;
                    } else {
                        self.report(Event::TryingAgain {
                            error: error.to_string(),
                        });
                        self.pause(PAUSE).await?;
                    }
                }
                Failure::Refused(409) => {
                    conflicts += 1;
                    if conflicts >= CONFLICTS_BEFORE_ASKING {
                        conflicts = 0;
                        self.confirm(Problem::LightsCannotTurnOnConflicts {
                            error: error.to_string(),
                        })
                        .await?;
                    } else {
                        self.pause(PAUSE).await?;
                    }
                    self.activate().await?;
                }
                _ => return Err(cannot("turn the lights on", &error)),
            }
        }
    }

    /// Has the user put the camera where it belongs for a view.
    async fn position_camera(&mut self, view: CaptureView, reason: AimReason) -> Result<(), Stop> {
        self.check_interrupt()?;
        self.report(Event::ProgressEnd);
        let aim = Aim {
            view,
            kind: self.options.kind,
            reason,
        };
        match self.interrupt.guard(self.rig.aim(aim)).await {
            None => Err(Stop::Interrupted),
            Some(result) => result.map_err(Stop::Failed),
        }
    }

    /// Starts a new attempt at a view.
    async fn start(&mut self, view: CaptureView) -> Result<Begun, Stop> {
        let id = self.id();
        // The preview may have outlasted the idle timeout.
        let status = self.activate().await?;
        // Attempts up to this one were taken before, possibly from elsewhere.
        let before = view_status(&status, view)
            .and_then(|v| v.latest.as_ref())
            .map_or(0, |latest| latest.attempt);
        let mut light_failures = 0;
        let mut refusals = 0;
        loop {
            self.check_interrupt()?;
            let result = self
                .send(async |api: &B| api.start_view(&id, view).await)
                .await?;
            match &result {
                Ok(_) => self.outage_over(),
                Err(error) => match failure(error) {
                    Failure::Unreachable => {
                        let pause = self.outage_failed(error);
                        self.pause(pause).await?;
                    }
                    Failure::Refused(503) => {
                        self.outage_over();
                        light_failures += 1;
                        if light_failures >= LIGHT_ATTEMPTS {
                            light_failures = 0;
                            self.confirm(Problem::LightsCannotBeSet {
                                error: error.to_string(),
                            })
                            .await?;
                        } else {
                            self.report(Event::TryingAgain {
                                error: error.to_string(),
                            });
                            self.pause(PAUSE).await?;
                        }
                    }
                    Failure::Refused(409 | 500) => {
                        self.outage_over();
                        refusals += 1;
                        self.report(Event::StartRefused {
                            view,
                            error: error.to_string(),
                        });
                        if refusals >= REFUSALS_BEFORE_ASKING {
                            refusals = 0;
                            self.confirm(Problem::ViewCannotStart {
                                view,
                                error: error.to_string(),
                            })
                            .await?;
                        } else {
                            self.pause(PAUSE).await?;
                        }
                    }
                    _ => return Err(cannot("start the view", error)),
                },
            }
            // Whether or not the request seemed to work, this tells what there is now.
            let status = self.current_status().await?;
            let ours = |attempt| match &result {
                Ok(response) => attempt == response.attempt,
                Err(_) => attempt > before,
            };
            if let Some(latest) = view_status(&status, view).and_then(|v| v.latest.as_ref())
                && status.current_view == Some(view)
                && ours(latest.attempt)
                && latest.step != CaptureStep::Complete
            {
                return Ok(Begun {
                    attempt: latest.attempt,
                    step: latest.step,
                    ready: status.lights_ready,
                });
            }
            if result.is_ok() {
                refusals += 1;
                if refusals >= REFUSALS_BEFORE_ASKING {
                    refusals = 0;
                    self.confirm(Problem::ViewKeepsBeingReplaced).await?;
                }
            }
        }
    }

    /// Tells how a completed view has turned out.
    async fn summarize(&mut self, view: CaptureView) -> Result<(), Stop> {
        let id = self.id();
        let status = self.read_status().await?;
        let light_count = status.light_count;
        let Some(completed) = view_status(&status, view).and_then(|v| v.completed.as_ref()) else {
            return Ok(());
        };
        self.report(Event::ViewComplete {
            view,
            detected: completed.detected,
            light_count,
            skipped: completed.skipped,
        });
        if completed.skipped > 0 {
            let detections = self
                .answered(async |api: &B| api.detections(&id, view).await)
                .await?;
            let lights = match detections {
                Ok(detections) => Ok(detections
                    .detections
                    .iter()
                    .filter(|light| light.skipped)
                    .map(|light| light.index)
                    .collect()),
                Err(error) => Err(error.to_string()),
            };
            self.report(Event::SkippedLights { view, lights });
        }
        if completed
            .detected
            .is_some_and(|detected| detected * 2 < light_count)
        {
            self.report(Event::FewLightsFound { view });
        }
        Ok(())
    }

    /// Gives the lights back, which is tried even after cancelling.
    async fn release(&mut self) {
        let Some(id) = self.session.clone() else {
            return;
        };
        if !std::mem::take(&mut self.may_hold_lights) {
            return;
        }
        let mut attempt = 1;
        loop {
            match self.api.release_session(&id).await {
                Ok(()) => {
                    self.report(Event::LightsReleased);
                    return;
                }
                Err(error)
                    if failure(&error) == Failure::Unreachable && attempt < RELEASE_ATTEMPTS =>
                {
                    attempt += 1;
                    sleep(PAUSE).await;
                }
                Err(error) => {
                    self.report(Event::CouldNotRelease {
                        error: explain(&error),
                    });
                    return;
                }
            }
        }
    }

    /// The computed positions as a points file, once the views are captured.
    pub async fn fetch_csv(&mut self) -> Result<Vec<u8>, Stop> {
        self.check_interrupt()?;
        let id = self.id();
        self.answered(async |api: &B| api.result_csv(&id).await)
            .await?
            .map_err(|error| {
                Stop::Failed(format!("cannot compute the positions: {}", explain(&error)))
            })
    }

    /// Makes the result the active points, which is repeated if there is no answer: applying twice
    /// does no harm.
    pub async fn apply(&mut self) -> Result<ReplacePointsResponse, Stop> {
        let id = self.id();
        loop {
            self.check_interrupt()?;
            let result = self
                .send(async |api: &B| api.apply_session(&id).await)
                .await?;
            match result {
                Ok(replaced) => {
                    self.outage_over();
                    return Ok(replaced);
                }
                Err(error) if failure(&error) == Failure::Unreachable => {
                    let pause = self.outage_failed(&error);
                    self.pause(pause).await?;
                }
                Err(error) => {
                    return Err(Stop::Failed(format!(
                        "cannot apply the positions: {}",
                        explain(&error)
                    )));
                }
            }
        }
    }
}

fn cannot(what: &str, error: &CaptureClientError) -> Stop {
    Stop::Failed(format!("cannot {what}: {}", explain(error)))
}

fn view_status(status: &CaptureSessionStatus, view: CaptureView) -> Option<&CaptureViewStatus> {
    status.views.iter().find(|v| v.view == view)
}
