//! What the screens say about what the driver reports and asks.

use rustmas_configurator_app_bridge::driver::{
    Aim, AimReason, Event, Level, Problem, Question, Spoiled,
};
use webapi_model::capture::{AnimationReload, CaptureKind, CaptureView, ReplacePointsResponse};

fn found(detected: Option<usize>) -> String {
    detected.map_or_else(|| "?".to_owned(), |count| count.to_string())
}

fn spoiled(reason: Spoiled) -> &'static str {
    match reason {
        Spoiled::Unknown => "nothing is known about its off picture",
        Spoiled::CameraReopened => "the camera has been opened again",
        Spoiled::UserAsked => "things may have changed while you were asked",
        Spoiled::TooOld => "more than a minute has passed since the off picture",
    }
}

/// A line for the log of a capture. `None` for what the screen shows in another way.
pub fn event(event: &Event) -> Option<(Level, String)> {
    let text = match event {
        Event::SessionKnown { .. }
        | Event::SessionForgotten
        | Event::Progress { .. }
        | Event::ProgressEnd
        | Event::Detection(_)
        | Event::Camera { .. } => return None,
        Event::SessionRecovered { session } => {
            format!("The session had been created although the answer got lost: {session}")
        }
        Event::SessionAlreadyActive => {
            "The session is active already. Make sure that nothing else is capturing it".to_owned()
        }
        Event::DebugImagesUnavailable => {
            "The session was created without debug images, which cannot be changed anymore"
                .to_owned()
        }
        Event::Capturing {
            session,
            light_count,
        } => format!("Capturing session {session} with {light_count} lights"),
        Event::NoPhysicalEndpoints => {
            "The backend has no physical light endpoints configured: no real lights will light \
             up. Check the `lights` list in its Rustmas.yaml"
                .to_owned()
        }
        Event::ViewAlreadyComplete {
            view,
            detected,
            light_count,
        } => format!(
            "The {view} view is complete already, with {} of {light_count} lights detected",
            found(*detected)
        ),
        Event::UnfinishedViewRedone { view } => {
            format!("Capturing the {view} view again was not finished, so it is done now")
        }
        Event::ViewStarted { view, .. } => format!("Capturing the {view} view"),
        Event::CameraReopening => "Opening the camera again".to_owned(),
        Event::CameraTrouble { reason } => reason.clone(),
        Event::PictureFailed { reason } => format!("Cannot take a picture: {reason}"),
        Event::LightSkipped { view, index } => format!("Skipped light {index} of the {view} view"),
        Event::LightGivingUp {
            index,
            attempts,
            error,
        } => format!("Light {index} could not be turned on in {attempts} attempts: {error}"),
        Event::Retaking { index, reason } => format!(
            "Taking both pictures of light {index} again, as {}",
            spoiled(*reason)
        ),
        Event::LightsNotSet { step, reason } => {
            format!("The lights could not be set for {step}: {reason}")
        }
        Event::CannotSetLights { step, error } => {
            format!("Cannot set the lights for {step}: {error}. Trying again...")
        }
        Event::TakingLightsAgain => "Taking the lights again".to_owned(),
        Event::LookingAgain { error } => format!("Looking at the session again: {error}"),
        Event::StepRefused { step, view, error } => format!("{step} of the {view} view: {error}"),
        Event::StartRefused { view, error } => format!("Starting the {view} view: {error}"),
        Event::TryingAgain { error } => format!("{error}. Trying again..."),
        Event::BackendFailed { error } => error.clone(),
        Event::ListingFailed { error } => format!("Listing the sessions: {error}"),
        Event::CreateFailed { error } => format!("Creating the session: {error}"),
        Event::OutageBegun { error } => format!("{error}. Trying again until it works"),
        Event::OutageContinues { seconds, error } => {
            format!("Still no answer after {seconds}s: {error}")
        }
        Event::OutageOver => "The backend answers again".to_owned(),
        Event::ViewComplete {
            view,
            detected,
            light_count,
            skipped,
        } => format!(
            "The {view} view is complete: {} of {light_count} lights detected, {skipped} skipped",
            found(*detected)
        ),
        Event::SkippedLights { view, lights } => match lights {
            Ok(lights) => format!(
                "Skipped lights of the {view} view: {}",
                lights
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Err(error) => {
                format!("Some lights of the {view} view were skipped (unknown which: {error})")
            }
        },
        Event::FewLightsFound { view } => format!(
            "Less than half of the lights were found from the {view}. If that is unexpected, \
             check that the lights work, look at the reference picture, and capture the view \
             again"
        ),
        Event::LightsReleased => "Released the lights".to_owned(),
        Event::CouldNotRelease { error } => format!(
            "Could not release the lights: {error}. The backend gives them back after its idle \
             timeout"
        ),
    };
    Some((event.level(), text))
}

/// What a problem asks the user to fix.
pub fn problem(problem: &Problem) -> String {
    match problem {
        Problem::CameraCannotOpen { reason } => format!(
            "The camera cannot be opened: {reason}. Check it, but keep the phone where it was, \
             as all pictures of a view must be taken from the same spot"
        ),
        Problem::ViewLost { view, reason } => {
            format!("{reason}. The {view} view has to be captured again from its first light")
        }
        Problem::CameraChanged { view, reason } => format!(
            "{reason}. This may be another camera, and its pictures cannot be mixed with the \
             earlier ones: the {view} view has to be captured again from its first light"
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
        Problem::ViewKeepsBeingReplaced => {
            "The started view keeps being replaced. Is something else capturing this session?"
                .to_owned()
        }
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
             keeping the phone where it is"
        ),
        Problem::UploadKeepsFailing { error } => format!(
            "This keeps failing: {error}. Check the camera, keeping the phone where it was, and \
             the backend"
        ),
        Problem::PicturesRetakenOften {
            view,
            index,
            reason,
        } => format!(
            "The pictures of light {index} of the {view} view have to be taken again and again, \
             as {}. Please check the camera, the lights, the network and the backend, keeping \
             the phone where it is",
            spoiled(*reason)
        ),
    }
}

pub fn question(question: &Question) -> String {
    match question {
        Question::Confirm(p) | Question::RetryOrSkip { problem: p, .. } => problem(p),
    }
}

/// Where to hold the phone.
pub fn side(kind: CaptureKind, view: CaptureView) -> &'static str {
    match (kind, view) {
        (CaptureKind::TwoD, _) => "",
        (_, CaptureView::Front) => "from the front",
        (_, CaptureView::Right) => {
            "from the right (90 degrees counterclockwise around the tree from the front)"
        }
        (_, CaptureView::Back) => "from the back (opposite the front)",
        (_, CaptureView::Left) => {
            "from the left (90 degrees clockwise around the tree from the front)"
        }
    }
}

pub fn aim(aim: &Aim) -> String {
    match aim.reason {
        AimReason::Position => {
            let side = side(aim.kind, aim.view);
            let side = if side.is_empty() {
                String::new()
            } else {
                format!(" {side}")
            };
            format!(
                "Position the phone to capture the lights{side}, and keep it still afterwards. \
                 All lights are on. Tap Start when ready."
            )
        }
        AimReason::CameraReopened => "The camera has been opened again, and it may not be the \
             same one as before. Check that it is exactly where it was: all pictures of a view \
             must be taken from the same spot. (If it isn't, stop: resuming captures this view \
             again.) Tap Continue when ready."
            .to_owned(),
    }
}

/// What applying the positions has done, in lines.
pub fn applied(replaced: &ReplacePointsResponse) -> Vec<String> {
    let mut lines = vec![format!(
        "Replaced the active points, there are {} now. The previous points file has been copied \
         to {} on the backend",
        replaced.point_count, replaced.backup
    )];
    match &replaced.animation {
        AnimationReload::NoAnimation => {}
        AnimationReload::Reloaded { animation_id } => {
            lines.push(format!("Restarted the animation {animation_id}"));
        }
        AnimationReload::TurnedOff {
            animation_id,
            reason,
        } => lines.push(format!(
            "The animation {animation_id} couldn't be started with the new points and has been \
             turned off: {reason}"
        )),
    }
    lines.push(
        "A visualizer open in a browser needs a page reload to show the new positions".to_owned(),
    );
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_events_of_the_screens_have_words_and_a_level() {
        let (level, text) = event(&Event::LightSkipped {
            view: CaptureView::Back,
            index: 4,
        })
        .unwrap();
        assert_eq!(level, Level::Warning);
        assert_eq!(text, "Skipped light 4 of the back view");
        assert!(event(&Event::ProgressEnd).is_none());
        assert!(
            event(&Event::Progress {
                view: CaptureView::Front,
                done: 1,
                total: 2,
                found: 1
            })
            .is_none()
        );
    }

    #[test]
    fn unknown_counts_are_question_marks() {
        let (_, text) = event(&Event::ViewComplete {
            view: CaptureView::Front,
            detected: None,
            light_count: 5,
            skipped: 0,
        })
        .unwrap();
        assert_eq!(
            text,
            "The front view is complete: ? of 5 lights detected, 0 skipped"
        );
    }

    #[test]
    fn a_2d_session_is_not_aimed_from_a_side() {
        let text = aim(&Aim {
            view: CaptureView::Front,
            kind: CaptureKind::TwoD,
            reason: AimReason::Position,
        });
        assert!(text.starts_with("Position the phone to capture the lights, and keep"));
        let text = aim(&Aim {
            view: CaptureView::Right,
            kind: CaptureKind::ThreeD,
            reason: AimReason::Position,
        });
        assert!(text.contains("from the right (90 degrees counterclockwise"));
    }

    #[test]
    fn the_outcome_of_applying_is_told() {
        let lines = applied(&ReplacePointsResponse {
            point_count: 3,
            backup: "captures/backups/x.csv".to_owned(),
            animation: AnimationReload::TurnedOff {
                animation_id: "moon".to_owned(),
                reason: "bad".to_owned(),
            },
        });
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("3 now"));
        assert!(lines[1].contains("moon") && lines[1].contains("turned off: bad"));
    }
}
