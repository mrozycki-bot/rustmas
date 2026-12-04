//! Capturing the steps of an attempt at a view: for every light a picture with all lights off and
//! one with only that light on, then the reference picture.

use super::*;

/// A light whose lights can't be set for the on picture is skipped after this many attempts.
const ON_ATTEMPTS: u32 = 3;
/// Steps in a row which get no answer, from a backend which otherwise answers, before the user is
/// asked.
const LOST_STEPS_BEFORE_ASKING: u32 = 10;
/// Failures of the camera in a row before it is opened again.
const CAMERA_FAILURES_BEFORE_REOPENING: u32 = 3;
/// How long after the off picture of a light the on picture may be taken. Later, what the camera
/// sees may have changed.
const MAX_PAIR_AGE: Duration = Duration::from_secs(60);
/// How often the pictures of a light are taken anew without anybody having a hand in it, before
/// the user is asked.
const RETAKES_BEFORE_ASKING: u32 = 3;

/// What has gone wrong since the last step which worked.
#[derive(Default)]
struct Setbacks {
    conflicts: u32,
    refusals: u32,
    lost: u32,
}

/// A count which starts over with every light.
#[derive(Default)]
struct PerLight {
    index: usize,
    count: u32,
}

impl PerLight {
    /// Counts one more for a light.
    fn add(&mut self, index: usize) -> u32 {
        if self.index != index {
            *self = Self { index, count: 0 };
        }
        self.count += 1;
        self.count
    }
}

/// When the off picture of a light has been taken, and what had happened until then.
struct OffPicture {
    index: usize,
    taken: Instant,
    camera_reopenings: u64,
    questions: u64,
}

/// Why an on picture taken now cannot be compared with the off picture of its light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spoiled {
    /// It hasn't been taken here, so nothing is known about it.
    Unknown,
    CameraReopened,
    UserAsked,
    TooOld,
}

impl Spoiled {
    fn reason(self) -> &'static str {
        match self {
            Spoiled::Unknown => "nothing is known about its off picture",
            Spoiled::CameraReopened => "the camera has been opened again",
            Spoiled::UserAsked => "things may have changed while you were asked",
            Spoiled::TooOld => "more than a minute has passed since the off picture",
        }
    }
}

/// Where the capture of an attempt at a view stands.
struct Steps {
    view: CaptureView,
    attempt: u32,
    light_count: usize,
    step: CaptureStep,
    /// Whether the lights show what `step` needs.
    ready: bool,
    /// Whether `step` and `ready` have to be read from the backend.
    stale: bool,
    /// Failures to set the lights for `step`, unless it is an on step.
    light_failures: u32,
    /// Failures to turn a light on for its on picture.
    on_failures: PerLight,
    /// Times the pictures of a light have been taken anew without anybody having a hand in it.
    retakes: PerLight,
    /// The latest off picture.
    off: Option<OffPicture>,
    /// Width and height of the frames the pictures of the attempt are made from.
    size: Option<(i32, i32)>,
    setbacks: Setbacks,
    /// Lights found so far.
    found: usize,
}

impl Steps {
    /// How the capture of the view ends if the camera delivers frames of another size than before.
    fn other_size(&self, (width, height): (i32, i32)) -> Option<ViewEnd> {
        let before = self.size.filter(|&before| before != (width, height))?;
        Some(ViewEnd::CameraChanged(format!(
            "The camera now delivers {width}x{height} pictures, but the earlier ones of the {} \
             view are {}x{}",
            self.view, before.0, before.1
        )))
    }
}

/// What to do about a step which has failed.
#[derive(Debug)]
enum Remedy {
    Retry,
    Skip(usize),
}

enum Refreshed {
    Complete,
    Current,
    /// The attempt isn't being captured anymore, for the reason given.
    Lost(String),
}

impl<B: Backend, R: Rig> Capture<B, R> {
    pub(super) async fn capture_steps(
        &mut self,
        view: CaptureView,
        light_count: usize,
        begun: Begun,
    ) -> Result<ViewEnd, Stop> {
        let id = self.id();
        let mut steps = Steps {
            view,
            attempt: begun.attempt,
            light_count,
            step: begun.step,
            ready: begun.ready,
            stale: false,
            light_failures: 0,
            on_failures: PerLight::default(),
            retakes: PerLight::default(),
            off: None,
            size: None,
            setbacks: Setbacks::default(),
            found: 0,
        };
        loop {
            self.check_interrupt()?;
            if steps.stale {
                match self.refresh(&mut steps).await? {
                    Refreshed::Complete => return Ok(ViewEnd::Complete),
                    Refreshed::Lost(reason) => return Ok(ViewEnd::Lost(reason)),
                    Refreshed::Current => continue,
                }
            }
            let done = match steps.step {
                CaptureStep::Light { index, .. } => index,
                CaptureStep::Reference | CaptureStep::Complete => light_count,
            };
            self.ui
                .progress(view.name(), done, light_count, steps.found);
            if steps.step == CaptureStep::Complete {
                return Ok(ViewEnd::Complete);
            }
            if let CaptureStep::Light {
                index,
                picture: CapturePicture::On,
            } = steps.step
                && let Some(spoiled) = self.spoiled(&steps, index)
                // If it is merely late, lights which are still being set are waited for first,
                // which has a limit of its own.
                && (steps.ready || spoiled != Spoiled::TooOld)
            {
                self.retake(&mut steps, index, spoiled).await?;
                continue;
            }
            if !steps.ready {
                self.sync(&mut steps).await?;
                continue;
            }

            // The lights have just been confirmed to show what is needed.
            let taken = self
                .take_picture(Instant::now() + self.options.settle)
                .await?;
            let Some(shot) = taken else {
                match self.recover_camera(&mut steps).await? {
                    Some(end) => return Ok(end),
                    None => continue,
                }
            };
            if let Some(end) = steps.other_size(shot.size) {
                return Ok(end);
            }
            steps.size = Some(shot.size);
            match steps.step {
                CaptureStep::Light {
                    index,
                    picture: CapturePicture::Off,
                } => {
                    steps.off = Some(OffPicture {
                        index,
                        taken: Instant::now(),
                        camera_reopenings: self.camera_reopenings,
                        questions: self.questions,
                    });
                }
                CaptureStep::Light { index, .. } => {
                    // Time has passed while taking it.
                    if let Some(spoiled) = self.spoiled(&steps, index) {
                        self.retake(&mut steps, index, spoiled).await?;
                        continue;
                    }
                }
                CaptureStep::Reference | CaptureStep::Complete => {}
            }
            let step = steps.step;
            let attempt = steps.attempt;
            let result = self
                .send(async |api: &B| match step {
                    CaptureStep::Light {
                        index,
                        picture: kind,
                    } => {
                        let picture = shot.picture.clone();
                        api.upload_light(&id, view, index, kind, attempt, picture)
                            .await
                    }
                    CaptureStep::Reference => {
                        let picture = shot.picture.clone();
                        api.upload_reference(&id, view, attempt, picture).await
                    }
                    CaptureStep::Complete => unreachable!("handled above"),
                })
                .await?;
            match result {
                Ok(response) => self.accept(&mut steps, response),
                Err(error) => match self.setback(&mut steps, &error).await? {
                    Remedy::Retry => steps.stale = true,
                    Remedy::Skip(index) => self.skip(&mut steps, index).await?,
                },
            }
        }
    }

    /// Why the off picture of a light is of no use for an on picture taken now, if it isn't.
    fn spoiled(&self, steps: &Steps, index: usize) -> Option<Spoiled> {
        let Some(off) = steps.off.as_ref().filter(|off| off.index == index) else {
            return Some(Spoiled::Unknown);
        };
        if off.camera_reopenings != self.camera_reopenings {
            Some(Spoiled::CameraReopened)
        } else if off.questions != self.questions {
            Some(Spoiled::UserAsked)
        } else if off.taken.elapsed() > MAX_PAIR_AGE {
            Some(Spoiled::TooOld)
        } else {
            None
        }
    }

    /// Goes back to the off picture of a light, so that both its pictures are taken anew.
    async fn retake(
        &mut self,
        steps: &mut Steps,
        index: usize,
        spoiled: Spoiled,
    ) -> Result<(), Stop> {
        // These need nobody, so they could go on forever.
        if matches!(spoiled, Spoiled::TooOld | Spoiled::Unknown)
            && steps.retakes.add(index) > RETAKES_BEFORE_ASKING
        {
            steps.retakes = PerLight::default();
            self.confirm(format!(
                "The pictures of light {index} of the {} view have to be taken again and again, \
                 as {}. Please check the camera, the lights, the network and the backend, keeping \
                 the camera where it is",
                steps.view,
                spoiled.reason()
            ))
            .await?;
        }
        self.ui.say(format!(
            "Taking both pictures of light {index} again, as {}",
            spoiled.reason()
        ));
        let id = self.id();
        let (view, attempt) = (steps.view, steps.attempt);
        let result = self
            .send(async |api: &B| api.retake_light(&id, view, index, attempt).await)
            .await?;
        match result {
            Ok(response) => {
                self.outage.over(&mut self.ui);
                let off = CaptureStep::Light {
                    index,
                    picture: CapturePicture::Off,
                };
                steps.stale = response.attempt != attempt || response.step != off;
                // Neither what has gone wrong with this light so far nor its failures to light up
                // are forgotten.
                steps.light_failures = 0;
                self.take_step(steps, &response);
            }
            Err(error) => {
                let remedy = self.setback(steps, &error).await?;
                steps.stale = true;
                if let Remedy::Skip(index) = remedy {
                    self.skip(steps, index).await?;
                }
            }
        }
        Ok(())
    }

    /// Takes over the step and the lights of an answer.
    fn take_step(&mut self, steps: &mut Steps, response: &CaptureStepResponse) {
        steps.step = response.step;
        steps.ready = response.lights_ready;
        if !response.lights_ready && response.step != CaptureStep::Complete {
            self.ui.warn(format!(
                "The lights could not be set for {}: {}",
                response.step,
                response.light_error.as_deref().unwrap_or("unknown reason")
            ));
        }
    }

    /// Takes over the answer to an accepted upload or skip.
    fn accept(&mut self, steps: &mut Steps, response: CaptureStepResponse) {
        self.outage.over(&mut self.ui);
        if let Some(detection) = &response.detection
            && detection.confidence > 0.3
        {
            steps.found += 1;
        }
        // Anything else means that something else has changed the session.
        steps.stale = response.attempt != steps.attempt
            || response.step != successor(steps.step, steps.light_count);
        steps.light_failures = 0;
        steps.setbacks = Setbacks::default();
        self.take_step(steps, &response);
    }

    /// Reads where the attempt stands.
    async fn refresh(&mut self, steps: &mut Steps) -> Result<Refreshed, Stop> {
        let completed = |status: &CaptureSessionStatus| {
            view_status(status, steps.view)
                .and_then(|v| v.completed.as_ref())
                .is_some_and(|completed| completed.attempt == steps.attempt)
        };
        let mut status = self.read_status().await?;
        // A complete view needs no lights.
        if completed(&status) {
            return Ok(Refreshed::Complete);
        }
        if !status.active {
            self.ui.say("Taking the lights again");
            status = self.activate().await?;
            if completed(&status) {
                return Ok(Refreshed::Complete);
            }
        }
        let latest = view_status(&status, steps.view)
            .and_then(|v| v.latest.as_ref())
            .filter(|latest| {
                status.current_view == Some(steps.view) && latest.attempt == steps.attempt
            });
        let Some(latest) = latest else {
            return Ok(Refreshed::Lost(format!(
                "Attempt {} of the {} view isn't being captured anymore. Has something else been \
                 using this session?",
                steps.attempt, steps.view
            )));
        };
        if latest.step != steps.step {
            steps.light_failures = 0;
            steps.setbacks.refusals = 0;
        }
        if let Some(found) = latest.detected {
            steps.found = found;
        }
        steps.step = latest.step;
        steps.ready = status.lights_ready;
        steps.stale = false;
        Ok(Refreshed::Current)
    }

    /// Sets the lights for the expected step again.
    async fn sync(&mut self, steps: &mut Steps) -> Result<(), Stop> {
        let id = self.id();
        let view = steps.view;
        let result = self
            .send(async |api: &B| api.sync_view(&id, view).await)
            .await?;
        match result {
            Ok(response) => {
                self.outage.over(&mut self.ui);
                steps.light_failures = 0;
                steps.stale = response.attempt != steps.attempt || response.step != steps.step;
                steps.step = response.step;
                steps.ready = response.lights_ready;
            }
            // The backend has tried and the lights have not accepted the frame.
            Err(error) if failure(&error) == Failure::Refused(503) => {
                self.outage.over(&mut self.ui);
                let failures = match steps.step {
                    // Counted for the light as a whole: neither a success in between nor taking
                    // its pictures anew starts this over.
                    CaptureStep::Light {
                        index,
                        picture: CapturePicture::On,
                    } => steps.on_failures.add(index),
                    _ => {
                        steps.light_failures += 1;
                        steps.light_failures
                    }
                };
                match steps.step {
                    CaptureStep::Light {
                        index,
                        picture: CapturePicture::On,
                    } if failures >= ON_ATTEMPTS => {
                        self.ui.warn(format!(
                            "Light {index} could not be turned on in {failures} attempts, \
                             skipping it: {error}"
                        ));
                        self.skip(steps, index).await?;
                    }
                    step if failures >= LIGHT_ATTEMPTS => {
                        steps.light_failures = 0;
                        self.confirm(format!(
                            "The lights cannot be set for {step} of the {view} view: {error}. \
                             Please check them"
                        ))
                        .await?;
                    }
                    step => {
                        self.ui.warn(format!(
                            "Cannot set the lights for {step}: {error}. Trying again..."
                        ));
                        self.pause(PAUSE).await?;
                    }
                }
            }
            Err(error) => match self.setback(steps, &error).await? {
                Remedy::Retry => steps.stale = true,
                Remedy::Skip(index) => self.skip(steps, index).await?,
            },
        }
        Ok(())
    }

    /// Gives up on a light.
    async fn skip(&mut self, steps: &mut Steps, index: usize) -> Result<(), Stop> {
        let id = self.id();
        let (view, attempt) = (steps.view, steps.attempt);
        let result = self
            .send(async |api: &B| api.skip_light(&id, view, index, attempt).await)
            .await?;
        match result {
            Ok(response) => {
                self.ui
                    .warn(format!("Skipped light {index} of the {view} view"));
                self.accept(steps, response);
            }
            Err(error) => {
                // Another skip is only asked for after looking at the state again.
                self.setback(steps, &error).await?;
                steps.stale = true;
            }
        }
        Ok(())
    }

    /// Deals with a failed upload, sync or skip. The state has to be read again afterwards.
    async fn setback(
        &mut self,
        steps: &mut Steps,
        error: &CaptureClientError,
    ) -> Result<Remedy, Stop> {
        let step = steps.step;
        let view = steps.view;
        match failure(error) {
            Failure::Unreachable | Failure::Refused(503) => {
                let pause = self.outage.failed(&mut self.ui, error);
                self.pause(pause).await?;
                steps.setbacks.lost += 1;
                if steps.setbacks.lost >= LOST_STEPS_BEFORE_ASKING {
                    steps.setbacks.lost = 0;
                    self.confirm(format!(
                        "Requests for {step} of the {view} view keep failing: {}",
                        explain(error)
                    ))
                    .await?;
                }
            }
            Failure::Refused(409) => {
                self.outage.over(&mut self.ui);
                steps.setbacks.conflicts += 1;
                self.ui
                    .say(format!("Looking at the session again: {error}"));
                if steps.setbacks.conflicts >= CONFLICTS_BEFORE_ASKING {
                    steps.setbacks.conflicts = 0;
                    self.confirm(format!(
                        "The backend keeps refusing {step} of the {view} view: {error}. Is \
                         something else using it, or is its idle timeout very short?"
                    ))
                    .await?;
                } else {
                    let pause = Duration::from_millis(250) * steps.setbacks.conflicts;
                    self.pause(pause).await?;
                }
            }
            // The next picture won't be any smaller.
            Failure::Refused(413) => {
                self.outage.over(&mut self.ui);
                self.confirm(format!(
                    "{step} of the {view} view was refused as too large: {}. Please fix that, \
                     keeping the camera where it is",
                    explain(error)
                ))
                .await?;
            }
            Failure::Refused(status) => {
                self.outage.over(&mut self.ui);
                steps.setbacks.refusals += 1;
                self.ui.warn(format!("{step} of the {view} view: {error}"));
                if steps.setbacks.refusals < REFUSALS_BEFORE_ASKING {
                    self.pause(PAUSE).await?;
                    return Ok(Remedy::Retry);
                }
                steps.setbacks.refusals = 0;
                let problem = format!(
                    "This keeps failing: {error}. Check the camera, keeping it where it was, and \
                     the backend"
                );
                match step {
                    // Not if the backend itself fails: skipping wouldn't help.
                    CaptureStep::Light { index, .. } if status != 500 => {
                        let answer = self
                            .ask(format!(
                                "{problem}.\nPress Return to try again, or type s and press Return \
                                 to skip light {index}..."
                            ))
                            .await?;
                        if answer.eq_ignore_ascii_case("s") {
                            return Ok(Remedy::Skip(index));
                        }
                    }
                    _ => self.confirm(problem).await?,
                }
            }
            Failure::Hopeless => return Err(cannot("continue capturing", error)),
        }
        Ok(Remedy::Retry)
    }

    /// A picture delivered by the camera after `not_before`. `None` if the camera keeps failing.
    async fn take_picture(&mut self, not_before: Instant) -> Result<Option<Shot>, Stop> {
        for failures in 1..=CAMERA_FAILURES_BEFORE_REOPENING {
            let taken = self
                .interrupt
                .guard(self.rig.take_picture(not_before))
                .await
                .ok_or(Stop::Interrupted)?;
            match taken {
                Ok(shot) => return Ok(Some(shot)),
                Err(reason) => self.ui.warn(format!("Cannot take a picture: {reason}")),
            }
            if failures < CAMERA_FAILURES_BEFORE_REOPENING {
                self.pause(Duration::from_millis(200) * failures).await?;
            }
        }
        Ok(None)
    }

    /// Opens the camera again after it has failed, and has the user look at the preview before the
    /// view goes on. Returns how the view ends, if it cannot go on.
    async fn recover_camera(&mut self, steps: &mut Steps) -> Result<Option<ViewEnd>, Stop> {
        self.ui.finish_progress();
        let info = self.reopen_camera().await?;
        if let Some(end) = steps.other_size(info.size) {
            return Ok(Some(end));
        }
        // So that there is something to see.
        self.activate().await?;
        self.aim(steps.view).await?;
        self.preview(
            "The camera has been opened again, and it may not be the same one as before. Check in \
             the preview window that it is the right camera, exactly where it was: all pictures of \
             a view must be taken from the same spot. (If it isn't, stop with Ctrl-C: resuming \
             captures this view again.)\n\
             Press Return (here, or any key in the preview window) to continue capturing...",
        )
        .await?;
        steps.stale = true;
        Ok(None)
    }
}

/// The step which follows when the upload for `step` is accepted. Skipping a light leads to the
/// same step as its on picture.
pub(super) fn successor(step: CaptureStep, light_count: usize) -> CaptureStep {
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
