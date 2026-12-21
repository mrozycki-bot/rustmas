//! What the capture screen shows, as a function of what happens. Pure, so that it is tested on
//! the host.

use rustmas_configurator_app_bridge::{
    Outcome, Translator,
    driver::{Aim, Event, Level, Question},
};
use webapi_model::capture::{CaptureDetection, CaptureKind, CaptureView};

use crate::words;

/// Lines of the log which are kept.
const LOG_LINES: usize = 200;

/// Minimum confidence for a light detection to count as found (matches the backend).
pub const DETECTION_CONFIDENCE_THRESHOLD: f64 = 0.3;

pub fn is_detected(detection: &CaptureDetection) -> bool {
    detection.confidence > DETECTION_CONFIDENCE_THRESHOLD
}

/// Progress and timing for the currently capturing view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureProgress {
    pub view: CaptureView,
    pub done: usize,
    pub total: usize,
    pub found: usize,
    /// Monotonic timestamp (ms) when this progress run started.
    pub started_at_ms: u64,
    /// `done` count at `started_at_ms` (non-zero when resuming mid-view).
    pub start_done: usize,
    /// Monotonic timestamp (ms) when `done` last increased.
    pub last_advance_at_ms: u64,
    /// Latest monotonic timestamp (ms) observed.
    pub now_ms: u64,
}

impl CaptureProgress {
    fn new(view: CaptureView, done: usize, total: usize, found: usize, now_ms: u64) -> Self {
        Self {
            view,
            done,
            total,
            found,
            started_at_ms: now_ms,
            start_done: done,
            last_advance_at_ms: now_ms,
            now_ms,
        }
    }

    fn update(
        &self,
        view: CaptureView,
        done: usize,
        total: usize,
        found: usize,
        now_ms: u64,
    ) -> Self {
        if self.view != view || done < self.start_done {
            return Self::new(view, done, total, found, now_ms);
        }
        let now_ms = now_ms.max(self.now_ms);
        let last_advance_at_ms = if done > self.done {
            now_ms
        } else {
            self.last_advance_at_ms
        };
        Self {
            view,
            done,
            total,
            found,
            started_at_ms: self.started_at_ms,
            start_done: self.start_done,
            last_advance_at_ms,
            now_ms,
        }
    }

    /// Whole seconds elapsed since this capture run started.
    pub fn elapsed_secs(&self) -> u64 {
        self.now_ms.saturating_sub(self.started_at_ms) / 1000
    }

    /// Estimated remaining seconds for the current view, or `None` until at least one light
    /// completes in this run.
    pub fn eta_secs(&self) -> Option<u64> {
        let remaining = self.total.saturating_sub(self.done);
        if remaining == 0 {
            return Some(0);
        }
        let completed = self.done.saturating_sub(self.start_done);
        if completed == 0 {
            return None;
        }
        let completed_elapsed_ms = self.last_advance_at_ms.saturating_sub(self.started_at_ms);
        let rate_ms = completed_elapsed_ms as u128 / completed as u128;
        let base_eta_ms = (completed_elapsed_ms as u128 * remaining as u128) / completed as u128;
        let since_last_ms =
            (self.now_ms.saturating_sub(self.last_advance_at_ms) as u128).min(rate_ms);
        let eta_ms = base_eta_ms.saturating_sub(since_last_ms);
        Some(((eta_ms + 500) / 1000) as u64)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaptureState {
    pub translator: Translator,
    pub kind: CaptureKind,
    pub log: Vec<(Level, String)>,
    /// The view being captured, its light counts, and timing.
    pub progress: Option<CaptureProgress>,
    pub last_detection: Option<CaptureDetection>,
    /// What the camera delivers and which locks apply.
    pub camera: Option<String>,
    /// Uploaded picture dimensions `(width, height)` for mapping detections onto the viewfinder.
    pub camera_size: Option<(u32, u32)>,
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
    Event(Event, u64),
    Tick(u64),
    Camera(String),
    CameraSize(u32, u32),
    Aim(u64, Aim),
    Ask(u64, Question),
    /// The user has answered what was put to them.
    Answered,
    Stopping,
    Finished(Outcome),
}

impl Default for CaptureState {
    fn default() -> Self {
        Self::new(Translator::default(), CaptureKind::ThreeD)
    }
}

impl CaptureState {
    pub fn new(translator: Translator, kind: CaptureKind) -> Self {
        Self {
            translator,
            kind,
            log: Vec::new(),
            progress: None,
            last_detection: None,
            camera: None,
            camera_size: None,
            aim: None,
            ask: None,
            session: None,
            stopping: false,
            outcome: None,
        }
    }

    pub fn reduce(&self, action: CaptureAction) -> Self {
        let mut next = self.clone();
        match action {
            CaptureAction::Translator(translator) => next.translator = translator,
            CaptureAction::Event(event, now_ms) => match &event {
                Event::Progress {
                    view,
                    done,
                    total,
                    found,
                } => {
                    next.progress = Some(match next.progress {
                        Some(prev) => prev.update(*view, *done, *total, *found, now_ms),
                        None => CaptureProgress::new(*view, *done, *total, *found, now_ms),
                    });
                }
                Event::ProgressEnd => {
                    next.progress = None;
                    next.last_detection = None;
                }
                Event::Detection(detection) => next.last_detection = Some(detection.clone()),
                Event::SessionKnown { session } => next.session = Some(session.clone()),
                Event::SessionForgotten => next.session = None,
                Event::Camera { description } => next.camera = Some(description.clone()),
                event => {
                    if matches!(event, Event::ViewStarted { .. }) {
                        next.last_detection = None;
                    }
                    if let Some(line) = words::event(&next.translator, event) {
                        next.log.push(line);
                        if next.log.len() > LOG_LINES {
                            next.log.remove(0);
                        }
                    }
                }
            },
            CaptureAction::Tick(now_ms) => {
                if let Some(progress) = &mut next.progress {
                    progress.now_ms = progress.now_ms.max(now_ms);
                }
            }
            CaptureAction::Camera(description) => next.camera = Some(description),
            CaptureAction::CameraSize(width, height) => {
                if width > 0 && height > 0 {
                    next.camera_size = Some((width, height));
                }
            }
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
                next.progress = None;
                next.last_detection = None;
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
        let state = CaptureState::default().reduce(CaptureAction::Event(
            Event::Progress {
                view: CaptureView::Front,
                done: 3,
                total: 10,
                found: 2,
            },
            1_000,
        ));
        let progress = state.progress.expect("progress should be present");
        assert_eq!(
            (progress.view, progress.done, progress.total, progress.found),
            (CaptureView::Front, 3, 10, 2)
        );
        let state = state.reduce(CaptureAction::Event(Event::ProgressEnd, 2_000));
        assert_eq!(state.progress, None);
    }

    #[test]
    fn elapsed_and_eta_track_capture_progress() {
        let state = CaptureState::default().reduce(CaptureAction::Event(
            Event::Progress {
                view: CaptureView::Front,
                done: 0,
                total: 10,
                found: 0,
            },
            1_000,
        ));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 0);
        assert_eq!(progress.eta_secs(), None);

        // Tick before the first light completes: elapsed advances, ETA stays unknown.
        let state = state.reduce(CaptureAction::Tick(2_500));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 1);
        assert_eq!(progress.eta_secs(), None);

        // First light finishes after 2s -> 9 remaining * 2s = 18s ETA.
        let state = state.reduce(CaptureAction::Event(
            Event::Progress {
                view: CaptureView::Front,
                done: 1,
                total: 10,
                found: 1,
            },
            3_000,
        ));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 2);
        assert_eq!(progress.eta_secs(), Some(18));

        // Second tick mid-light counts ETA down smoothly without jumping up.
        let state = state.reduce(CaptureAction::Tick(4_000));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 3);
        assert_eq!(progress.eta_secs(), Some(17));

        // If a light stalls longer than average, ETA clamps at the end of its slot instead of
        // dropping to zero.
        let state = state.reduce(CaptureAction::Tick(10_000));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 9);
        assert_eq!(progress.eta_secs(), Some(16));

        // Reaching total sets ETA to 0.
        let state = state.reduce(CaptureAction::Event(
            Event::Progress {
                view: CaptureView::Front,
                done: 10,
                total: 10,
                found: 9,
            },
            21_000,
        ));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 20);
        assert_eq!(progress.eta_secs(), Some(0));
    }

    #[test]
    fn resuming_mid_view_bases_eta_on_lights_captured_in_this_run() {
        let state = CaptureState::default()
            .reduce(CaptureAction::Event(
                Event::Progress {
                    view: CaptureView::Front,
                    done: 50,
                    total: 100,
                    found: 45,
                },
                5_000,
            ))
            .reduce(CaptureAction::Event(
                Event::Progress {
                    view: CaptureView::Front,
                    done: 52,
                    total: 100,
                    found: 47,
                },
                9_000,
            ));
        let progress = state.progress.unwrap();
        assert_eq!(progress.elapsed_secs(), 4);
        // 2 lights in 4s = 2s/light; 48 remaining = 96s.
        assert_eq!(progress.eta_secs(), Some(96));
    }

    #[test]
    fn switching_views_resets_timing() {
        let state = CaptureState::default()
            .reduce(CaptureAction::Event(
                Event::Progress {
                    view: CaptureView::Front,
                    done: 0,
                    total: 10,
                    found: 0,
                },
                1_000,
            ))
            .reduce(CaptureAction::Event(
                Event::Progress {
                    view: CaptureView::Right,
                    done: 0,
                    total: 10,
                    found: 0,
                },
                15_000,
            ));
        let progress = state.progress.unwrap();
        assert_eq!(progress.view, CaptureView::Right);
        assert_eq!(progress.elapsed_secs(), 0);
        assert_eq!(progress.eta_secs(), None);
    }

    #[test]
    fn warnings_are_logged_and_what_has_a_place_of_its_own_is_not() {
        let state = CaptureState::default()
            .reduce(CaptureAction::Event(Event::LightsReleased, 0))
            .reduce(CaptureAction::Event(
                Event::Camera {
                    description: "1920×1080".to_owned(),
                },
                0,
            ))
            .reduce(CaptureAction::Event(
                Event::Capturing {
                    session: "s1".to_owned(),
                    light_count: 10,
                },
                0,
            ))
            .reduce(CaptureAction::Event(
                Event::ViewStarted {
                    view: CaptureView::Front,
                    attempt: 1,
                },
                0,
            ))
            .reduce(CaptureAction::Event(Event::NoPhysicalEndpoints, 0))
            .reduce(CaptureAction::Event(
                Event::LightSkipped {
                    view: CaptureView::Front,
                    index: 3,
                },
                0,
            ));
        assert_eq!(state.log.len(), 2);
        assert_eq!(state.log[1].0, Level::Warning);
        assert_eq!(state.camera.as_deref(), Some("1920×1080"));
    }

    #[test]
    fn the_log_has_a_limit() {
        let mut state = CaptureState::default();
        for _ in 0..LOG_LINES + 10 {
            state = state.reduce(CaptureAction::Event(Event::LightsReleased, 0));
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

    #[test]
    fn detection_success_uses_backend_threshold_and_clears_between_views() {
        let ok = CaptureDetection {
            index: 1,
            x: 100,
            y: 200,
            confidence: 0.31,
        };
        let miss = CaptureDetection {
            index: 2,
            x: 150,
            y: 250,
            confidence: 0.3,
        };
        assert!(is_detected(&ok));
        assert!(!is_detected(&miss));

        let state = CaptureState::default()
            .reduce(CaptureAction::CameraSize(1920, 1080))
            .reduce(CaptureAction::Event(Event::Detection(ok.clone()), 1_000));
        assert_eq!(state.camera_size, Some((1920, 1080)));
        assert_eq!(state.last_detection, Some(ok));

        let state = state.reduce(CaptureAction::Event(Event::ProgressEnd, 2_000));
        assert_eq!(state.last_detection, None);
    }
}
