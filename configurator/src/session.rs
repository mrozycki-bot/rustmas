//! Capturing a session, following the protocol in `webapi/CAPTURE_API.md`.
//!
//! The backend knows which step is expected. After anything unforeseen its status is read and the
//! capture continues from there, always with a new picture. Trouble which may pass is waited out;
//! where it takes someone to fix something, the user is asked. Giving up is for what cannot be
//! helped and for Ctrl-C.
//!
//! The two pictures of a light are compared with each other, so they must belong together: if much
//! time has passed since the off picture, or something may have changed, both are taken anew. All
//! pictures of a view must come from the same camera in the same place: after the camera has been
//! opened again, the user confirms that with the preview.

mod requests;
mod setup;
mod steps;

use std::{path::PathBuf, time::Duration};

use rustmas_webapi_client::capture::CaptureClientError;
use tokio::time::{Instant, sleep, timeout};
use url::Url;
use webapi_model::capture::{
    CaptureKind, CapturePicture, CaptureSessionStatus, CaptureStep, CaptureStepResponse,
    CaptureView, CaptureViewStatus, CreateCaptureSessionRequest, MAX_CAPTURE_LIGHT_COUNT,
};

use crate::{
    api::{ApiResult, Backend, Failure, SHORT_RETRIES, explain, failure, retry},
    commands::report_replaced,
    console::{Interrupt, Ui},
    output,
};

use self::requests::Outage;
#[cfg(test)]
use self::steps::successor;

pub const DEFAULT_LIGHT_COUNT: usize = 500;
pub const DEFAULT_SERVER: &str = "http://localhost:8081/";

/// Failures to set the lights for anything else before the user is asked to check them.
const LIGHT_ATTEMPTS: u32 = 3;
/// Failed or rejected requests in a row before the user is asked.
const REFUSALS_BEFORE_ASKING: u32 = 3;
/// Requests in a row which don't fit the state of the backend before the user is asked.
const CONFLICTS_BEFORE_ASKING: u32 = 8;
const RELEASE_ATTEMPTS: u32 = 3;
/// Failures to open the camera again before the user is asked.
const CAMERA_OPENINGS_BEFORE_ASKING: u32 = 3;
/// How long a request which is on its way is waited for after Ctrl-C.
const PATIENCE_AFTER_INTERRUPT: Duration = Duration::from_secs(15);
const PAUSE: Duration = Duration::from_secs(1);

/// What an opened camera delivers.
#[derive(Debug, Clone)]
pub struct CameraInfo {
    pub description: String,
    /// Width and height of its frames.
    pub size: (i32, i32),
}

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
    /// Shows the live picture until the user is ready.
    async fn preview(&mut self) -> Result<(), String>;
    /// Forgets what the user has typed so far.
    fn discard_input(&mut self);
    /// A line typed by the user. `None` if there can be none. Can be cancelled.
    async fn read_line(&mut self) -> Option<String>;
}

/// Why capturing has stopped.
#[derive(Debug, PartialEq)]
pub enum Stop {
    Interrupted,
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Options {
    pub kind: CaptureKind,
    /// `None` for [`DEFAULT_LIGHT_COUNT`], or the count of the resumed session.
    pub light_count: Option<usize>,
    /// The session to resume.
    pub session: Option<String>,
    /// Completed views to capture again.
    pub redo: Vec<CaptureView>,
    pub output: PathBuf,
    pub apply: bool,
    /// How long the lights and the camera get to catch up after the lights have been set.
    pub settle: Duration,
    pub debug_images: bool,
    /// The address of the backend, ending in a slash.
    pub server: Url,
}

impl Options {
    /// How to call the program again, without the session.
    fn command(&self) -> String {
        let command = match self.kind {
            CaptureKind::ThreeD => "capture",
            CaptureKind::TwoD => "capture2d",
        };
        format!(
            "rustmas-configurator{} {command}",
            server_option(&self.server)
        )
    }
}

/// The `--server` option which a command needs to reach `server`.
fn server_option(server: &Url) -> String {
    if server.as_str() == DEFAULT_SERVER {
        String::new()
    } else {
        format!(" --server {server}")
    }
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
    pub ui: Ui,
    interrupt: Interrupt,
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
    pub fn new(api: B, rig: R, interrupt: Interrupt, options: Options) -> Self {
        Self {
            api,
            rig,
            ui: Ui::default(),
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

    #[cfg(test)]
    pub fn rig(&self) -> &R {
        &self.rig
    }

    /// Captures all views which need it, releases the lights, and saves (and applies) the result.
    pub async fn run(&mut self) -> Result<(), Stop> {
        let captured = self.capture().await;
        self.ui.finish_progress();
        self.release().await;
        let outcome = match captured {
            Ok(()) => self.finish().await,
            Err(stop) => Err(stop),
        };
        self.ui.finish_progress();
        if let Some(id) = self.session.clone() {
            self.ui.say(format!("Session ID: {id}"));
            if outcome.is_err() {
                let hint = self.resume_hint(&id);
                self.ui.say(hint);
            }
        }
        outcome
    }

    fn resume_hint(&self, id: &str) -> String {
        let redo: String = self
            .redo_pending
            .iter()
            .map(|view| format!(" --redo {view}"))
            .collect();
        format!(
            "To resume, run `{} --session {id}{redo}` with your other options. Completed views are \
             kept; an unfinished view is captured again from its first light.",
            self.options.command()
        )
    }

    async fn capture(&mut self) -> Result<(), Stop> {
        let status = self.prepare().await?;
        let id = status.id.clone();
        self.ui.say(format!(
            "Capturing session {id} with {} lights. If this stops, it can be resumed with \
             --session {id}",
            status.light_count
        ));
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
            self.ui.warn(
                "The backend has no physical light endpoints configured: no real lights will light \
                 up. Check the `lights` list in its Rustmas.yaml",
            );
        }
    }

    async fn open_camera(&mut self) -> Result<(), Stop> {
        self.check_interrupt()?;
        let opened = self.interrupt.guard(self.rig.open_camera()).await;
        match opened.ok_or(Stop::Interrupted)? {
            Ok(info) => {
                self.ui.say(info.description);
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
            self.ui.say("Opening the camera again");
            self.camera_reopenings += 1;
            let opened = self.interrupt.guard(self.rig.open_camera()).await;
            match opened.ok_or(Stop::Interrupted)? {
                Ok(info) => {
                    self.ui.say(info.description.clone());
                    return Ok(info);
                }
                Err(reason) => {
                    self.ui.warn(&reason);
                    failures += 1;
                    if failures >= CAMERA_OPENINGS_BEFORE_ASKING {
                        failures = 0;
                        self.confirm(format!(
                            "The camera cannot be opened: {reason}. Check it, but keep it where \
                             it was, as all pictures of a view must be taken from the same spot"
                        ))
                        .await?;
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
            self.position_camera(view).await?;
            let begun = self.start(view).await?;
            self.redo_pending.retain(|&pending| pending != view);
            match self.capture_steps(view, light_count, begun).await? {
                ViewEnd::Complete => break,
                ViewEnd::Lost(reason) => {
                    self.confirm(format!(
                        "{reason}. The {view} view has to be captured again from its first light"
                    ))
                    .await?;
                }
                ViewEnd::CameraChanged(reason) => {
                    let id = self.id();
                    self.confirm(format!(
                        "{reason}. This may be another camera, and its pictures cannot be mixed \
                         with the earlier ones: the {view} view has to be captured again from its \
                         first light. Make sure that the right camera is available, then continue, \
                         or stop with Ctrl-C and run again with --session {id}"
                    ))
                    .await?;
                    // The right one may be back.
                    self.reopen_camera().await?;
                }
            }
        }
        self.ui.finish_progress();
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
                    self.confirm(format!(
                        "Cannot take the lights: {error}. Release the other session, or wait until \
                         it gives up the lights"
                    ))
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
                        self.confirm(format!(
                            "The lights cannot be turned on: {error}. Please check them"
                        ))
                        .await?;
                    } else {
                        self.ui.warn(format!("{error}. Trying again..."));
                        self.pause(PAUSE).await?;
                    }
                }
                Failure::Refused(409) => {
                    conflicts += 1;
                    if conflicts >= CONFLICTS_BEFORE_ASKING {
                        conflicts = 0;
                        self.confirm(format!("The lights cannot be turned on: {error}"))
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
    async fn position_camera(&mut self, view: CaptureView) -> Result<(), Stop> {
        let side = match (self.options.kind, view) {
            (CaptureKind::TwoD, _) => "",
            (_, CaptureView::Front) => " from the front",
            (_, CaptureView::Right) => {
                " from the right (90 degrees counterclockwise around the tree from the front)"
            }
            (_, CaptureView::Back) => " from the back (opposite the front)",
            (_, CaptureView::Left) => {
                " from the left (90 degrees clockwise around the tree from the front)"
            }
        };
        self.preview(format!(
            "Position the camera to capture the lights{side}, and keep it still afterwards.\n\
             Press Return (here, or any key in the preview window) to start capturing..."
        ))
        .await
    }

    /// Shows the live picture until the user has confirmed what `request` asks for.
    async fn preview(&mut self, request: impl AsRef<str>) -> Result<(), Stop> {
        self.check_interrupt()?;
        self.ui.finish_progress();
        self.rig.discard_input();
        self.ui.say(request);
        match self.interrupt.guard(self.rig.preview()).await {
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
                Ok(_) => self.outage.over(&mut self.ui),
                Err(error) => match failure(error) {
                    Failure::Unreachable => {
                        let pause = self.outage.failed(&mut self.ui, error);
                        self.pause(pause).await?;
                    }
                    Failure::Refused(503) => {
                        self.outage.over(&mut self.ui);
                        light_failures += 1;
                        if light_failures >= LIGHT_ATTEMPTS {
                            light_failures = 0;
                            self.confirm(format!(
                                "The lights cannot be set: {error}. Please check them"
                            ))
                            .await?;
                        } else {
                            self.ui.warn(format!("{error}. Trying again..."));
                            self.pause(PAUSE).await?;
                        }
                    }
                    Failure::Refused(409 | 500) => {
                        self.outage.over(&mut self.ui);
                        refusals += 1;
                        self.ui.warn(format!("Starting the {view} view: {error}"));
                        if refusals >= REFUSALS_BEFORE_ASKING {
                            refusals = 0;
                            self.confirm(format!("The {view} view cannot be started: {error}"))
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
                    self.confirm(
                        "The started view keeps being replaced. Is something else capturing this \
                         session?",
                    )
                    .await?;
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
        let detected = completed
            .detected
            .map_or_else(|| "?".to_owned(), |count| count.to_string());
        self.ui.say(format!(
            "The {view} view is complete: {detected} of {light_count} lights detected, {} skipped",
            completed.skipped
        ));
        if completed.skipped > 0 {
            let detections = self
                .answered(async |api: &B| api.detections(&id, view).await)
                .await?;
            let skipped = match detections {
                Ok(detections) => detections
                    .detections
                    .iter()
                    .filter(|light| light.skipped)
                    .map(|light| light.index.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                Err(error) => format!("unknown ({error})"),
            };
            self.ui.warn(format!(
                "Skipped lights of the {view} view: {skipped}. To capture the view again, use \
                 --session {id} --redo {view}"
            ));
        }
        if completed
            .detected
            .is_some_and(|detected| detected * 2 < light_count)
        {
            self.ui.warn(format!(
                "Less than half of the lights were found from the {view}. If that is unexpected, \
                 check that the lights work and look at {}capture/sessions/{id}/views/{view}/\
                 reference/ in a browser. To capture the view again, use --session {id} --redo \
                 {view}",
                self.options.server
            ));
        }
        Ok(())
    }

    /// Gives the lights back, which is tried even after Ctrl-C.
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
                    self.ui.say("Released the lights");
                    return;
                }
                Err(error)
                    if failure(&error) == Failure::Unreachable && attempt < RELEASE_ATTEMPTS =>
                {
                    attempt += 1;
                    sleep(PAUSE).await;
                }
                Err(error) => {
                    self.ui.warn(format!(
                        "Could not release the lights: {}. The backend gives them back after its \
                         idle timeout (10 minutes by default)",
                        explain(&error)
                    ));
                    return;
                }
            }
        }
    }

    /// Computes the result, applies it if asked to, and writes it to the output file.
    async fn finish(&mut self) -> Result<(), Stop> {
        self.check_interrupt()?;
        let id = self.id();
        let csv = self
            .answered(async |api: &B| api.result_csv(&id).await)
            .await?
            .map_err(|error| {
                Stop::Failed(format!(
                    "cannot compute the positions: {}. Views can be captured again with --session \
                     {id} --redo VIEW",
                    explain(&error)
                ))
            })?;
        let output = self.options.output.clone();
        // Before applying, which replaces the file if it is the active points file of a backend on
        // this computer.
        let backup = output::back_up(&output);
        if let Ok(Some(backup)) = &backup {
            self.ui.say(format!(
                "The previous {} has been copied to {}",
                output.display(),
                backup.display()
            ));
        }
        // Before the file is written, which may be the active points file itself: applying backs
        // up what is in there.
        let applied = if self.options.apply {
            self.apply().await
        } else {
            Ok(())
        };
        let written = backup.and_then(|_| output::replace(&output, &csv));
        if let Err(reason) = written {
            let mut message = format!(
                "{reason}. The result stays on the backend: run again with --session {id} and \
                 another -o"
            );
            if let Err(Stop::Failed(apply)) = applied {
                message = format!("{apply}. Also, {message}");
            }
            return Err(Stop::Failed(message));
        }
        self.ui
            .say(format!("Light positions written to {}", output.display()));
        applied?;
        if !self.options.apply {
            self.ui.say(format!(
                "To make them the active ones, run `rustmas-configurator{} apply --session {id}`",
                server_option(&self.options.server)
            ));
        }
        Ok(())
    }

    async fn apply(&mut self) -> Result<(), Stop> {
        let id = self.id();
        loop {
            self.check_interrupt()?;
            let result = self
                .send(async |api: &B| api.apply_session(&id).await)
                .await?;
            match result {
                Ok(replaced) => {
                    self.outage.over(&mut self.ui);
                    report_replaced(&mut self.ui, &replaced);
                    return Ok(());
                }
                // Applying twice does no harm.
                Err(error) if failure(&error) == Failure::Unreachable => {
                    let pause = self.outage.failed(&mut self.ui, &error);
                    self.pause(pause).await?;
                }
                Err(error) => {
                    return Err(Stop::Failed(format!(
                        "cannot apply the positions: {}. Try again with `apply --session {id}`",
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

#[cfg(test)]
mod tests;
