//! What the capture screen shows, as a function of what happens. Pure, so that it is tested on
//! the host.

use rustmas_configurator_app_bridge::{
    Outcome, Translator,
    driver::{Aim, Event, Level, Question},
};
use webapi_model::capture::{CaptureDetection, CaptureView};

use crate::words;

/// Lines of the log which are kept.
const LOG_LINES: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptureState {
    pub translator: Translator,
    pub log: Vec<(Level, String)>,
    /// The view, lights done, lights in all, and lights found.
    pub progress: Option<(CaptureView, usize, usize, usize)>,
    pub last_detection: Option<CaptureDetection>,
    /// What the camera delivers and which locks apply.
    pub camera: Option<String>,
    /// The user is to aim the phone: the request to answer.
    pub aim: Option<(u64, Aim)>,
    /// The user is asked something: the request to answer.
    pub ask: Option<(u64, Question)>,
    pub session: Option<String>,
    pub stopping: bool,
    pub outcome: Option<Outcome>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureAction {
    Translator(Translator),
    Event(Event),
    Camera(String),
    Aim(u64, Aim),
    Ask(u64, Question),
    /// The user has answered what was put to them.
    Answered,
    Stopping,
    Finished(Outcome),
}

impl CaptureState {
    pub fn with_translator(translator: Translator) -> Self {
        Self {
            translator,
            ..Self::default()
        }
    }

    pub fn reduce(&self, action: CaptureAction) -> Self {
        let mut next = self.clone();
        match action {
            CaptureAction::Translator(translator) => next.translator = translator,
            CaptureAction::Event(event) => match &event {
                Event::Progress {
                    view,
                    done,
                    total,
                    found,
                } => next.progress = Some((*view, *done, *total, *found)),
                Event::ProgressEnd => next.progress = None,
                Event::Detection(detection) => next.last_detection = Some(detection.clone()),
                Event::SessionKnown { session } => next.session = Some(session.clone()),
                Event::SessionForgotten => next.session = None,
                Event::Camera { description } => next.camera = Some(description.clone()),
                event => {
                    if let Some(line) = words::event(&next.translator, event) {
                        next.log.push(line);
                        if next.log.len() > LOG_LINES {
                            next.log.remove(0);
                        }
                    }
                }
            },
            CaptureAction::Camera(description) => next.camera = Some(description),
            CaptureAction::Aim(id, aim) => {
                next.ask = None;
                next.aim = Some((id, aim));
            }
            CaptureAction::Ask(id, question) => {
                next.aim = None;
                next.ask = Some((id, question));
            }
            CaptureAction::Answered => {
                next.aim = None;
                next.ask = None;
            }
            CaptureAction::Stopping => next.stopping = true,
            CaptureAction::Finished(outcome) => {
                next.aim = None;
                next.ask = None;
                next.stopping = false;
                next.outcome = Some(outcome);
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use rustmas_configurator_app_bridge::driver::{AimReason, Problem};
    use webapi_model::capture::CaptureKind;

    use super::*;

    fn aim() -> Aim {
        Aim {
            view: CaptureView::Front,
            kind: CaptureKind::TwoD,
            reason: AimReason::Position,
        }
    }

    #[test]
    fn progress_is_shown_until_it_ends() {
        let state = CaptureState::default().reduce(CaptureAction::Event(Event::Progress {
            view: CaptureView::Front,
            done: 3,
            total: 10,
            found: 2,
        }));
        assert_eq!(state.progress, Some((CaptureView::Front, 3, 10, 2)));
        let state = state.reduce(CaptureAction::Event(Event::ProgressEnd));
        assert_eq!(state.progress, None);
    }

    #[test]
    fn warnings_are_logged_and_what_has_a_place_of_its_own_is_not() {
        let state = CaptureState::default()
            .reduce(CaptureAction::Event(Event::LightsReleased))
            .reduce(CaptureAction::Event(Event::Camera {
                description: "1920x1080".to_owned(),
            }))
            .reduce(CaptureAction::Event(Event::NoPhysicalEndpoints));
        assert_eq!(state.log.len(), 2);
        assert_eq!(state.log[1].0, Level::Warning);
        assert_eq!(state.camera.as_deref(), Some("1920x1080"));
    }

    #[test]
    fn the_log_has_a_limit() {
        let mut state = CaptureState::default();
        for _ in 0..LOG_LINES + 10 {
            state = state.reduce(CaptureAction::Event(Event::LightsReleased));
        }
        assert_eq!(state.log.len(), LOG_LINES);
    }

    #[test]
    fn one_thing_at_a_time_is_put_to_the_user() {
        let state = CaptureState::default().reduce(CaptureAction::Aim(1, aim()));
        assert!(state.aim.is_some() && state.ask.is_none());
        let state = state.reduce(CaptureAction::Ask(
            2,
            Question::Confirm(Problem::ViewKeepsBeingReplaced),
        ));
        assert!(state.aim.is_none() && state.ask.is_some());
        let state = state.reduce(CaptureAction::Answered);
        assert!(state.aim.is_none() && state.ask.is_none());
    }

    #[test]
    fn the_end_clears_what_was_asked() {
        let state = CaptureState::default()
            .reduce(CaptureAction::Aim(1, aim()))
            .reduce(CaptureAction::Stopping)
            .reduce(CaptureAction::Finished(Outcome::Stopped { session: None }));
        assert!(state.aim.is_none() && !state.stopping);
        assert_eq!(state.outcome, Some(Outcome::Stopped { session: None }));
    }
}
