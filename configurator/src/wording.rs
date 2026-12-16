//! The words of the terminal for what the driver reports and asks. They are those which the
//! configurator used before the driver was a crate of its own.

use rustmas_capture_driver::{Aim, AimReason, Event, Problem, Question, Spoiled};
use url::Url;
use webapi_model::capture::{CaptureKind, CaptureView};

use crate::session::server_option;

/// What the words depend on.
pub struct Context {
    pub server: Url,
    /// The session, once it is known.
    pub session: Option<String>,
}

impl Context {
    fn session(&self) -> &str {
        self.session.as_deref().unwrap_or("ID")
    }
}

fn detected(detected: Option<usize>) -> String {
    detected.map_or_else(|| "?".to_owned(), |count| count.to_string())
}

fn reason(reason: Spoiled) -> &'static str {
    match reason {
        Spoiled::Unknown => "nothing is known about its off picture",
        Spoiled::CameraReopened => "the camera has been opened again",
        Spoiled::UserAsked => "things may have changed while you were asked",
        Spoiled::TooOld => "more than a minute has passed since the off picture",
    }
}

/// What to say about an event. `None` for those which are shown some other way, or not at all.
pub fn event(context: &Context, event: &Event) -> Option<String> {
    let session = context.session();
    Some(match event {
        Event::SessionKnown { .. }
        | Event::SessionForgotten
        | Event::ViewStarted { .. }
        | Event::Progress { .. }
        | Event::ProgressEnd
        | Event::Detection(_) => return None,
        Event::SessionRecovered { session } => {
            format!("The session had been created although the answer got lost: {session}")
        }
        Event::SessionAlreadyActive => "The session is active already. Make sure that nothing \
                                        else is capturing it right now"
            .to_owned(),
        Event::DebugImagesUnavailable => {
            "The session was created without --debug-images, which cannot be changed anymore"
                .to_owned()
        }
        Event::Capturing {
            session,
            light_count,
        } => format!(
            "Capturing session {session} with {light_count} lights. If this stops, it can be \
             resumed with --session {session}"
        ),
        Event::NoPhysicalEndpoints => "The backend has no physical light endpoints configured: \
                                       no real lights will light up. Check the `lights` list in \
                                       its Rustmas.yaml"
            .to_owned(),
        Event::ViewAlreadyComplete {
            view,
            detected: found,
            light_count,
        } => format!(
            "The {view} view is complete already, with {} of {light_count} lights detected (use \
             --redo {view} to capture it again)",
            detected(*found)
        ),
        Event::UnfinishedViewRedone { view } => {
            format!("Capturing the {view} view again was not finished, so it is done now")
        }
        Event::Camera { description } => description.clone(),
        Event::CameraReopening => "Opening the camera again".to_owned(),
        Event::CameraTrouble { reason } => reason.clone(),
        Event::PictureFailed { reason } => format!("Cannot take a picture: {reason}"),
        Event::LightSkipped { view, index } => {
            format!("Skipped light {index} of the {view} view")
        }
        Event::LightGivingUp {
            index,
            attempts,
            error,
        } => format!(
            "Light {index} could not be turned on in {attempts} attempts, skipping it: {error}"
        ),
        Event::Retaking {
            index,
            reason: spoiled,
        } => format!(
            "Taking both pictures of light {index} again, as {}",
            reason(*spoiled)
        ),
        Event::LightsNotSet { step, reason } => {
            format!("The lights could not be set for {step}: {reason}")
        }
        Event::CannotSetLights { step, error } => {
            format!("Cannot set the lights for {step}: {error}. Trying again...")
        }
        Event::TakingLightsAgain => "Taking the lights again".to_owned(),
        Event::LookingAgain { error } => format!("Looking at the session again: {error}"),
        Event::StepRefused { step, view, error } => {
            format!("{step} of the {view} view: {error}")
        }
        Event::StartRefused { view, error } => format!("Starting the {view} view: {error}"),
        Event::TryingAgain { error } => format!("{error}. Trying again..."),
        Event::BackendFailed { error } => error.clone(),
        Event::ListingFailed { error } => format!("Listing the sessions: {error}"),
        Event::CreateFailed { error } => format!("Creating the session: {error}"),
        Event::OutageBegun { error } => {
            format!("{error}\nTrying again until it works (Ctrl-C to stop)")
        }
        Event::OutageContinues { seconds, error } => {
            format!("Still no answer after {seconds}s: {error}")
        }
        Event::OutageOver => "The backend answers again".to_owned(),
        Event::ViewComplete {
            view,
            detected: found,
            light_count,
            skipped,
        } => format!(
            "The {view} view is complete: {} of {light_count} lights detected, {skipped} skipped",
            detected(*found)
        ),
        Event::SkippedLights { view, lights } => {
            let skipped = match lights {
                Ok(lights) => lights
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                Err(error) => format!("unknown ({error})"),
            };
            format!(
                "Skipped lights of the {view} view: {skipped}. To capture the view again, use \
                 --session {session} --redo {view}"
            )
        }
        Event::FewLightsFound { view } => format!(
            "Less than half of the lights were found from the {view}. If that is unexpected, \
             check that the lights work and look at {}capture/sessions/{session}/views/{view}/\
             reference/ in a browser. To capture the view again, use --session {session} --redo \
             {view}",
            context.server
        ),
        Event::LightsReleased => "Released the lights".to_owned(),
        Event::CouldNotRelease { error } => format!(
            "Could not release the lights: {error}. The backend gives them back after its idle \
             timeout (10 minutes by default)"
        ),
    })
}

fn problem(context: &Context, problem: &Problem) -> String {
    match problem {
        Problem::CameraCannotOpen { reason } => format!(
            "The camera cannot be opened: {reason}. Check it, but keep it where it was, as all \
             pictures of a view must be taken from the same spot"
        ),
        Problem::ViewLost { view, reason } => {
            format!("{reason}. The {view} view has to be captured again from its first light")
        }
        Problem::CameraChanged { view, reason } => format!(
            "{reason}. This may be another camera, and its pictures cannot be mixed with the \
             earlier ones: the {view} view has to be captured again from its first light. Make \
             sure that the right camera is available, then continue, or stop with Ctrl-C and run \
             again with --session {}",
            context.session()
        ),
        Problem::LightsBusy { error } => format!(
            "Cannot take the lights: {error}. Release the other session, or wait until it gives \
             up the lights"
        ),
        Problem::LightsCannotTurnOn { error } => {
            format!("The lights cannot be turned on: {error}. Please check them")
        }
        Problem::LightsCannotTurnOnConflicts { error } => {
            format!("The lights cannot be turned on: {error}")
        }
        Problem::BackendKeepsFailing { error } => format!("The backend keeps failing: {error}"),
        Problem::LightsCannotBeSet { error } => {
            format!("The lights cannot be set: {error}. Please check them")
        }
        Problem::ViewCannotStart { view, error } => {
            format!("The {view} view cannot be started: {error}")
        }
        Problem::ViewKeepsBeingReplaced => "The started view keeps being replaced. Is something \
                                            else capturing this session?"
            .to_owned(),
        Problem::LightsCannotBeSetFor { step, view, error } => format!(
            "The lights cannot be set for {step} of the {view} view: {error}. Please check them"
        ),
        Problem::RequestsKeepFailing { step, view, error } => {
            format!("Requests for {step} of the {view} view keep failing: {error}")
        }
        Problem::BackendKeepsRefusing { step, view, error } => format!(
            "The backend keeps refusing {step} of the {view} view: {error}. Is something else \
             using it, or is its idle timeout very short?"
        ),
        Problem::PictureTooLarge { step, view, error } => format!(
            "{step} of the {view} view was refused as too large: {error}. Please fix that, \
             keeping the camera where it is"
        ),
        Problem::UploadKeepsFailing { error } => format!(
            "This keeps failing: {error}. Check the camera, keeping it where it was, and the \
             backend"
        ),
        Problem::PicturesRetakenOften {
            view,
            index,
            reason: spoiled,
        } => format!(
            "The pictures of light {index} of the {view} view have to be taken again and again, \
             as {}. Please check the camera, the lights, the network and the backend, keeping \
             the camera where it is",
            reason(*spoiled)
        ),
    }
}

/// What to say when asking.
pub fn question(context: &Context, question: &Question) -> String {
    match question {
        Question::Confirm(problem_) => format!(
            "{}.\nPress Return to continue, or Ctrl-C to stop...",
            problem(context, problem_)
        ),
        Question::RetryOrSkip {
            problem: problem_,
            index,
        } => format!(
            "{}.\nPress Return to try again, or type s and press Return to skip light {index}...",
            problem(context, problem_)
        ),
    }
}

/// What to say when the camera is to be aimed.
pub fn aim(aim: &Aim) -> String {
    match aim.reason {
        AimReason::Position => {
            let side = match (aim.kind, aim.view) {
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
            format!(
                "Position the camera to capture the lights{side}, and keep it still afterwards.\n\
                 Press Return (here, or any key in the preview window) to start capturing..."
            )
        }
        AimReason::CameraReopened => "The camera has been opened again, and it may not be the \
             same one as before. Check in the preview window that it is the right camera, exactly \
             where it was: all pictures of a view must be taken from the same spot. (If it \
             isn't, stop with Ctrl-C: resuming captures this view again.)\n\
             Press Return (here, or any key in the preview window) to continue capturing..."
            .to_owned(),
    }
}

/// How to call the program again, without the session.
pub fn command(kind: CaptureKind, server: &Url) -> String {
    let command = match kind {
        CaptureKind::ThreeD => "capture",
        CaptureKind::TwoD => "capture2d",
    };
    format!("rustmas-configurator{} {command}", server_option(server))
}

/// What to do after an interruption, if the session is known.
pub fn parting_words(session: &str) -> String {
    format!(
        "Session {session} may still hold the lights until its idle timeout; resume with \
         --session {session}."
    )
}
