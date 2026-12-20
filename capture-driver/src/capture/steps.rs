//! Capturing the steps of an attempt at a view: for every light a picture with all lights off and
//! one with only that light on, then the reference picture.

use super::*;
use crate::api::PendingUpload;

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

/// A picture already taken for the next step while the previous upload was finishing on the
/// backend.
struct PrefetchedShot {
    step: CaptureStep,
    shot: Shot,
    taken: Instant,
}

pub(super) use crate::types::Spoiled;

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
    /// Picture taken for the next step while the previous upload was finishing.
    prefetched: Option<PrefetchedShot>,
    /// Consecutive failures of the camera since the last successful picture.
    camera_failures: u32,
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
            prefetched: None,
            camera_failures: 0,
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
            self.report(Event::Progress {
                view,
                done,
                total: light_count,
                found: steps.found,
            });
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
            let (shot, shot_taken) = match steps.prefetched.take().filter(|p| p.step == steps.step)
            {
                Some(prefetched) => {
                    steps.camera_failures = 0;
                    (prefetched.shot, prefetched.taken)
                }
                None => {
                    let taken = self
                        .take_picture(
                            Instant::now() + self.options.settle,
                            &mut steps.camera_failures,
                        )
                        .await?;
                    let Some(shot) = taken else {
                        match self.recover_camera(&mut steps).await? {
                            Some(end) => return Ok(end),
                            None => continue,
                        }
                    };
                    (shot, Instant::now())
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
                        taken: shot_taken,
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
            let (result, next_shot) = match step {
                CaptureStep::Light {
                    index,
                    picture: kind,
                } => {
                    self.upload_light_pipelined(
                        &id,
                        view,
                        index,
                        kind,
                        attempt,
                        light_count,
                        &shot,
                        &mut steps.camera_failures,
                    )
                    .await?
                }
                CaptureStep::Reference => {
                    let result = self
                        .send(async |api: &B| {
                            let picture = shot.picture.clone();
                            api.upload_reference(&id, view, attempt, picture).await
                        })
                        .await?;
                    (result, None)
                }
                CaptureStep::Complete => unreachable!("handled above"),
            };
            match result {
                Ok(response) => {
                    self.accept(&mut steps, response);
                    if let Some(prefetched) = next_shot
                        && !steps.stale
                        && steps.ready
                        && steps.step == prefetched.step
                    {
                        steps.prefetched = Some(prefetched);
                    }
                }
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
            self.confirm(Problem::PicturesRetakenOften {
                view: steps.view,
                index,
                reason: spoiled,
            })
            .await?;
        }
        self.report(Event::Retaking {
            index,
            reason: spoiled,
        });
        let id = self.id();
        let (view, attempt) = (steps.view, steps.attempt);
        let result = self
            .send(async |api: &B| api.retake_light(&id, view, index, attempt).await)
            .await?;
        match result {
            Ok(response) => {
                self.outage_over();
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
            self.report(Event::LightsNotSet {
                step: response.step,
                reason: response
                    .light_error
                    .as_deref()
                    .unwrap_or("unknown reason")
                    .to_owned(),
            });
        }
    }

    /// Takes over the answer to an accepted upload or skip.
    fn accept(&mut self, steps: &mut Steps, response: CaptureStepResponse) {
        self.outage_over();
        if let Some(detection) = &response.detection {
            if detection.confidence > 0.3 {
                steps.found += 1;
            }
            self.report(Event::Detection(detection.clone()));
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
            self.report(Event::TakingLightsAgain);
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
                self.outage_over();
                steps.light_failures = 0;
                steps.stale = response.attempt != steps.attempt || response.step != steps.step;
                steps.step = response.step;
                steps.ready = response.lights_ready;
            }
            // The backend has tried and the lights have not accepted the frame.
            Err(error) if failure(&error) == Failure::Refused(503) => {
                self.outage_over();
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
                        self.report(Event::LightGivingUp {
                            index,
                            attempts: failures,
                            error: error.to_string(),
                        });
                        self.skip(steps, index).await?;
                    }
                    step if failures >= LIGHT_ATTEMPTS => {
                        steps.light_failures = 0;
                        self.confirm(Problem::LightsCannotBeSetFor {
                            step,
                            view,
                            error: error.to_string(),
                        })
                        .await?;
                    }
                    step => {
                        self.report(Event::CannotSetLights {
                            step,
                            error: error.to_string(),
                        });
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
                self.report(Event::LightSkipped { view, index });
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
                let pause = self.outage_failed(error);
                self.pause(pause).await?;
                steps.setbacks.lost += 1;
                if steps.setbacks.lost >= LOST_STEPS_BEFORE_ASKING {
                    steps.setbacks.lost = 0;
                    self.confirm(Problem::RequestsKeepFailing {
                        step,
                        view,
                        error: explain(error),
                    })
                    .await?;
                }
            }
            Failure::Refused(409) => {
                self.outage_over();
                steps.setbacks.conflicts += 1;
                self.report(Event::LookingAgain {
                    error: error.to_string(),
                });
                if steps.setbacks.conflicts >= CONFLICTS_BEFORE_ASKING {
                    steps.setbacks.conflicts = 0;
                    self.confirm(Problem::BackendKeepsRefusing {
                        step,
                        view,
                        error: error.to_string(),
                    })
                    .await?;
                } else {
                    let pause = Duration::from_millis(250) * steps.setbacks.conflicts;
                    self.pause(pause).await?;
                }
            }
            // The next picture won't be any smaller.
            Failure::Refused(413) => {
                self.outage_over();
                self.confirm(Problem::PictureTooLarge {
                    step,
                    view,
                    error: explain(error),
                })
                .await?;
            }
            Failure::Refused(status) => {
                self.outage_over();
                steps.setbacks.refusals += 1;
                self.report(Event::StepRefused {
                    step,
                    view,
                    error: error.to_string(),
                });
                if steps.setbacks.refusals < REFUSALS_BEFORE_ASKING {
                    self.pause(PAUSE).await?;
                    return Ok(Remedy::Retry);
                }
                steps.setbacks.refusals = 0;
                let problem = Problem::UploadKeepsFailing {
                    error: error.to_string(),
                };
                match step {
                    // Not if the backend itself fails: skipping wouldn't help.
                    CaptureStep::Light { index, .. } if status != 500 => {
                        let answer = self.ask(Question::RetryOrSkip { problem, index }).await?;
                        if answer == Answer::Skip {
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

    /// Uploads a light picture and, if the backend reports in the response headers that the lights
    /// are already ready for the next step, takes the next picture while the backend finishes
    /// processing this one.
    #[allow(clippy::too_many_arguments)]
    async fn upload_light_pipelined(
        &mut self,
        id: &str,
        view: CaptureView,
        index: usize,
        kind: CapturePicture,
        attempt: u32,
        light_count: usize,
        shot: &Shot,
        camera_failures: &mut u32,
    ) -> Result<(ApiResult<CaptureStepResponse>, Option<PrefetchedShot>), Stop> {
        let start = self
            .send(async |api: &B| {
                let picture = shot.picture.clone();
                api.start_upload_light(id, view, index, kind, attempt, picture)
                    .await
            })
            .await?;
        let pending = match start {
            Ok(pending) => pending,
            Err(error) => return Ok((Err(error), None)),
        };
        let next_step = successor(
            CaptureStep::Light {
                index,
                picture: kind,
            },
            light_count,
        );
        if !pending.lights_ready() || next_step == CaptureStep::Complete {
            let given_up = async {
                self.interrupt.wait().await;
                sleep(PATIENCE_AFTER_CANCEL).await;
            };
            let result = tokio::select! {
                result = pending.finish() => Ok(result),
                () = given_up => Err(Stop::Interrupted),
            }?;
            return Ok((result, None));
        }

        let not_before = Instant::now() + self.options.settle;
        let (finish_res, next_res) = {
            let interrupt = &self.interrupt;
            let finish = async {
                let given_up = async {
                    interrupt.wait().await;
                    sleep(PATIENCE_AFTER_CANCEL).await;
                };
                tokio::select! {
                    result = pending.finish() => Ok(result),
                    () = given_up => Err(Stop::Interrupted),
                }
            };
            let rig = &mut self.rig;
            let take_next = async {
                let taken = interrupt.guard(rig.take_picture(not_before)).await?;
                Some(taken.map(|shot| (shot, Instant::now())))
            };
            tokio::pin!(finish);
            tokio::pin!(take_next);

            tokio::select! {
                next_res = &mut take_next => {
                    let finish_res = finish.await;
                    (finish_res, next_res)
                }
                finish_res = &mut finish => {
                    let want_next = matches!(
                        &finish_res,
                        Ok(Ok(response))
                            if response.attempt == attempt
                                && response.step == next_step
                                && response.lights_ready
                    );
                    let next_res = if want_next {
                        take_next.await
                    } else {
                        None
                    };
                    (finish_res, next_res)
                }
            }
        };
        let result = finish_res?;
        let prefetched = match next_res {
            Some(Ok((shot, taken))) => Some(PrefetchedShot {
                step: next_step,
                shot,
                taken,
            }),
            Some(Err(reason)) => {
                self.report(Event::PictureFailed { reason });
                *camera_failures += 1;
                None
            }
            None => None,
        };
        Ok((result, prefetched))
    }

    /// A picture delivered by the camera after `not_before`. `None` if the camera keeps failing.
    async fn take_picture(
        &mut self,
        not_before: Instant,
        camera_failures: &mut u32,
    ) -> Result<Option<Shot>, Stop> {
        while *camera_failures < CAMERA_FAILURES_BEFORE_REOPENING {
            if *camera_failures > 0 {
                self.pause(Duration::from_millis(200) * *camera_failures)
                    .await?;
            }
            let taken = self
                .interrupt
                .guard(self.rig.take_picture(not_before))
                .await
                .ok_or(Stop::Interrupted)?;
            match taken {
                Ok(shot) => {
                    *camera_failures = 0;
                    return Ok(Some(shot));
                }
                Err(reason) => {
                    self.report(Event::PictureFailed { reason });
                    *camera_failures += 1;
                }
            }
        }
        *camera_failures = 0;
        Ok(None)
    }

    /// Opens the camera again after it has failed, and has the user look at the preview before the
    /// view goes on. Returns how the view ends, if it cannot go on.
    async fn recover_camera(&mut self, steps: &mut Steps) -> Result<Option<ViewEnd>, Stop> {
        self.report(Event::ProgressEnd);
        let info = self.reopen_camera().await?;
        if let Some(end) = steps.other_size(info.size) {
            return Ok(Some(end));
        }
        // So that there is something to see.
        self.activate().await?;
        self.aim(steps.view).await?;
        self.position_camera(steps.view, AimReason::CameraReopened)
            .await?;
        steps.stale = true;
        Ok(None)
    }
}

/// The step which follows when the upload for `step` is accepted. Skipping a light leads to the
/// same step as its on picture.
pub(crate) fn successor(step: CaptureStep, light_count: usize) -> CaptureStep {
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
