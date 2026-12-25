//! What the screens say about what the driver reports and asks, formatted via Fluent.

use rustmas_configurator_app_bridge::{
    Translator,
    driver::{Aim, AimReason, Event, Level, Problem, Question, Spoiled},
};
use webapi_model::capture::{
    AnimationReload, CaptureKind, CaptureLightDetection, CapturePicture, CaptureSessionState,
    CaptureStep, CaptureTrunkAxes, CaptureView, ReplacePointsResponse,
};

pub fn app_title(t: &Translator) -> String {
    t.t("app-title")
}

/// View name in running text.
pub fn view_name(t: &Translator, view: CaptureView) -> String {
    t.t(match view {
        CaptureView::Front => "view-front",
        CaptureView::Right => "view-right",
        CaptureView::Back => "view-back",
        CaptureView::Left => "view-left",
    })
}

/// View label at the start of a line or list item.
pub fn view_label(t: &Translator, view: CaptureView) -> String {
    t.t(match view {
        CaptureView::Front => "view-label-front",
        CaptureView::Right => "view-label-right",
        CaptureView::Back => "view-label-back",
        CaptureView::Left => "view-label-left",
    })
}

pub fn step(t: &Translator, step: CaptureStep) -> String {
    match step {
        CaptureStep::Light {
            index,
            picture: CapturePicture::Off,
        } => t.t_args("step-light-off", &[("index", index.into())]),
        CaptureStep::Light {
            index,
            picture: CapturePicture::On,
        } => t.t_args("step-light-on", &[("index", index.into())]),
        CaptureStep::Reference => t.t("step-reference"),
        CaptureStep::Complete => t.t("step-complete"),
    }
}

fn found(detected: Option<usize>) -> String {
    detected.map_or_else(|| "?".to_owned(), |count| count.to_string())
}

fn spoiled(t: &Translator, reason: Spoiled) -> String {
    t.t(match reason {
        Spoiled::Unknown => "spoiled-unknown",
        Spoiled::CameraReopened => "spoiled-camera-reopened",
        Spoiled::UserAsked => "spoiled-user-asked",
        Spoiled::TooOld => "spoiled-too-old",
    })
}

/// A line for the log of a capture. `None` for what the screen shows in another way.
pub fn event(t: &Translator, event: &Event) -> Option<(Level, String)> {
    let text = match event {
        Event::SessionKnown { .. }
        | Event::SessionForgotten
        | Event::Capturing { .. }
        | Event::NoPhysicalEndpoints
        | Event::ViewStarted { .. }
        | Event::Progress { .. }
        | Event::ProgressEnd
        | Event::Detection(_)
        | Event::Camera { .. } => return None,
        Event::SessionRecovered { session } => {
            t.t_args("event-session-recovered", &[("session", session.into())])
        }
        Event::SessionAlreadyActive => t.t("event-session-already-active"),
        Event::DebugImagesUnavailable => t.t("event-debug-images-unavailable"),
        Event::ViewAlreadyComplete {
            view,
            detected,
            light_count,
        } => t.t_args(
            "event-view-already-complete",
            &[
                ("view", view_name(t, *view).into()),
                ("detected", found(*detected).into()),
                ("total", (*light_count).into()),
            ],
        ),
        Event::UnfinishedViewRedone { view } => t.t_args(
            "event-unfinished-view-redone",
            &[("view", view_name(t, *view).into())],
        ),
        Event::CameraReopening => t.t("event-camera-reopening"),
        Event::CameraTrouble { reason } => reason.clone(),
        Event::PictureFailed { reason } => {
            t.t_args("event-picture-failed", &[("reason", reason.into())])
        }
        Event::LightSkipped { view, index } => t.t_args(
            "event-light-skipped",
            &[
                ("view", view_name(t, *view).into()),
                ("index", (*index).into()),
            ],
        ),
        Event::LightGivingUp {
            index,
            attempts,
            error,
        } => t.t_args(
            "event-light-giving-up",
            &[
                ("index", (*index).into()),
                ("attempts", (*attempts).into()),
                ("error", error.into()),
            ],
        ),
        Event::Retaking { index, reason } => t.t_args(
            "event-retaking",
            &[
                ("index", (*index).into()),
                ("reason", spoiled(t, *reason).into()),
            ],
        ),
        Event::LightsNotSet { step: s, reason } => t.t_args(
            "event-lights-not-set",
            &[("step", step(t, *s).into()), ("reason", reason.into())],
        ),
        Event::CannotSetLights { step: s, error } => t.t_args(
            "event-cannot-set-lights",
            &[("step", step(t, *s).into()), ("error", error.into())],
        ),
        Event::TakingLightsAgain => t.t("event-taking-lights-again"),
        Event::LookingAgain { error } => {
            t.t_args("event-looking-again", &[("error", error.into())])
        }
        Event::StepRefused {
            step: s,
            view,
            error,
        } => t.t_args(
            "event-step-refused",
            &[
                ("step", step(t, *s).into()),
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Event::StartRefused { view, error } => t.t_args(
            "event-start-refused",
            &[
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Event::TryingAgain { error } => t.t_args("event-trying-again", &[("error", error.into())]),
        Event::BackendFailed { error } => error.clone(),
        Event::ListingFailed { error } => {
            t.t_args("event-listing-failed", &[("error", error.into())])
        }
        Event::CreateFailed { error } => {
            t.t_args("event-create-failed", &[("error", error.into())])
        }
        Event::OutageBegun { error } => t.t_args("event-outage-begun", &[("error", error.into())]),
        Event::OutageContinues { seconds, error } => t.t_args(
            "event-outage-continues",
            &[("seconds", (*seconds).into()), ("error", error.into())],
        ),
        Event::OutageOver => t.t("event-outage-over"),
        Event::ViewComplete {
            view,
            detected,
            light_count,
            skipped,
        } => t.t_args(
            "event-view-complete",
            &[
                ("view", view_name(t, *view).into()),
                ("detected", found(*detected).into()),
                ("total", (*light_count).into()),
                ("skipped", (*skipped).into()),
            ],
        ),
        Event::SkippedLights { view, lights } => match lights {
            Ok(lights) => {
                let list = lights
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                t.t_args(
                    "event-skipped-lights",
                    &[
                        ("view", view_name(t, *view).into()),
                        ("lights", list.into()),
                    ],
                )
            }
            Err(error) => t.t_args(
                "event-skipped-lights-unknown",
                &[
                    ("view", view_name(t, *view).into()),
                    ("error", error.into()),
                ],
            ),
        },
        Event::FewLightsFound { view } => t.t_args(
            "event-few-lights-found",
            &[("view", view_name(t, *view).into())],
        ),
        Event::LightsReleased => t.t("event-lights-released"),
        Event::CouldNotRelease { error } => {
            t.t_args("event-could-not-release", &[("error", error.into())])
        }
    };
    Some((event.level(), text))
}

/// What a problem asks the user to fix.
pub fn problem(t: &Translator, problem: &Problem) -> String {
    match problem {
        Problem::CameraCannotOpen { reason } => {
            t.t_args("problem-camera-cannot-open", &[("reason", reason.into())])
        }
        Problem::ViewLost { view, reason } => t.t_args(
            "problem-view-lost",
            &[
                ("view", view_name(t, *view).into()),
                ("reason", reason.into()),
            ],
        ),
        Problem::CameraChanged { view, reason } => t.t_args(
            "problem-camera-changed",
            &[
                ("view", view_name(t, *view).into()),
                ("reason", reason.into()),
            ],
        ),
        Problem::LightsBusy { error } => {
            t.t_args("problem-lights-busy", &[("error", error.into())])
        }
        Problem::LightsCannotTurnOn { error } => {
            t.t_args("problem-lights-cannot-turn-on", &[("error", error.into())])
        }
        Problem::LightsCannotTurnOnConflicts { error } => t.t_args(
            "problem-lights-cannot-turn-on-conflicts",
            &[("error", error.into())],
        ),
        Problem::BackendKeepsFailing { error } => {
            t.t_args("problem-backend-keeps-failing", &[("error", error.into())])
        }
        Problem::LightsCannotBeSet { error } => {
            t.t_args("problem-lights-cannot-be-set", &[("error", error.into())])
        }
        Problem::ViewCannotStart { view, error } => t.t_args(
            "problem-view-cannot-start",
            &[
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Problem::ViewKeepsBeingReplaced => t.t("problem-view-keeps-being-replaced"),
        Problem::LightsCannotBeSetFor {
            step: s,
            view,
            error,
        } => t.t_args(
            "problem-lights-cannot-be-set-for",
            &[
                ("step", step(t, *s).into()),
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Problem::RequestsKeepFailing {
            step: s,
            view,
            error,
        } => t.t_args(
            "problem-requests-keep-failing",
            &[
                ("step", step(t, *s).into()),
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Problem::BackendKeepsRefusing {
            step: s,
            view,
            error,
        } => t.t_args(
            "problem-backend-keeps-refusing",
            &[
                ("step", step(t, *s).into()),
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Problem::PictureTooLarge {
            step: s,
            view,
            error,
        } => t.t_args(
            "problem-picture-too-large",
            &[
                ("step", step(t, *s).into()),
                ("view", view_name(t, *view).into()),
                ("error", error.into()),
            ],
        ),
        Problem::UploadKeepsFailing { error } => {
            t.t_args("problem-upload-keeps-failing", &[("error", error.into())])
        }
        Problem::PicturesRetakenOften {
            view,
            index,
            reason,
        } => t.t_args(
            "problem-pictures-retaken-often",
            &[
                ("view", view_name(t, *view).into()),
                ("index", (*index).into()),
                ("reason", spoiled(t, *reason).into()),
            ],
        ),
    }
}

pub fn question(t: &Translator, question: &Question) -> String {
    match question {
        Question::Confirm(p) | Question::RetryOrSkip { problem: p, .. } => problem(t, p),
    }
}

/// Where to hold the phone.
pub fn side(t: &Translator, kind: CaptureKind, view: CaptureView) -> String {
    if kind == CaptureKind::TwoD {
        return String::new();
    }
    t.t(match view {
        CaptureView::Front => "side-front",
        CaptureView::Right => "side-right",
        CaptureView::Back => "side-back",
        CaptureView::Left => "side-left",
    })
}

pub fn aim(t: &Translator, aim: &Aim) -> String {
    match aim.reason {
        AimReason::Position => {
            let side = side(t, aim.kind, aim.view);
            if side.is_empty() {
                t.t("aim-position")
            } else {
                t.t_args("aim-position-side", &[("side", side.into())])
            }
        }
        AimReason::CameraReopened => t.t("aim-camera-reopened"),
    }
}

/// What applying the positions has done, in lines.
pub fn applied(t: &Translator, replaced: &ReplacePointsResponse) -> Vec<String> {
    let mut lines = vec![t.t_args(
        "applied-replaced",
        &[("count", replaced.point_count.into())],
    )];
    match &replaced.animation {
        AnimationReload::NoAnimation => {}
        AnimationReload::Reloaded { animation_id } => {
            lines.push(t.t_args("applied-reloaded", &[("animation", animation_id.into())]));
        }
        AnimationReload::TurnedOff {
            animation_id,
            reason,
        } => lines.push(t.t_args(
            "applied-turned-off",
            &[
                ("animation", animation_id.into()),
                ("reason", reason.into()),
            ],
        )),
    }
    lines
}

pub fn progress_side(t: &Translator, kind: CaptureKind, view: CaptureView) -> String {
    let label = view_label(t, view);
    let views = kind.views();
    if views.len() <= 1 {
        return label;
    }
    let index = views.iter().position(|&v| v == view).map_or(1, |i| i + 1);
    t.t_args(
        "capture-view-of",
        &[
            ("view", label.into()),
            ("index", index.into()),
            ("total", views.len().into()),
        ],
    )
}

pub fn progress_counts(t: &Translator, done: usize, total: usize, found: usize) -> String {
    t.t_args(
        "capture-progress-counts",
        &[
            ("done", done.into()),
            ("total", total.into()),
            ("found", found.into()),
        ],
    )
}

pub fn duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

pub fn elapsed_line(t: &Translator, seconds: u64) -> String {
    t.t_args("capture-elapsed", &[("elapsed", duration(seconds).into())])
}

pub fn eta_line(t: &Translator, seconds: Option<u64>) -> String {
    let eta = seconds.map_or_else(|| "--:--".to_owned(), duration);
    t.t_args("capture-eta", &[("eta", eta.into())])
}

pub fn missing_views(t: &Translator, views: &[CaptureView]) -> String {
    let list = views
        .iter()
        .map(|&view| view_name(t, view))
        .collect::<Vec<_>>()
        .join(", ");
    t.t_args(
        "result-missing-views",
        &[("views", list.into()), ("count", views.len().into())],
    )
}

pub fn positions_summary(t: &Translator, found: usize, missing: usize) -> String {
    t.t_args(
        "result-positions-summary",
        &[("found", found.into()), ("missing", missing.into())],
    )
}

pub fn view_result_line(
    t: &Translator,
    light_count: usize,
    completed: Option<(Option<usize>, usize, usize)>,
) -> String {
    match completed {
        None => t.t("result-view-not-captured"),
        Some((detected, skipped, rejected)) => t.t_args(
            "result-view-completed",
            &[
                ("detected", found(detected).into()),
                ("total", light_count.into()),
                ("skipped", skipped.into()),
                ("rejected", rejected.into()),
            ],
        ),
    }
}

/// How large a byte count is, for people.
pub fn size_text(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    const TIB: u64 = 1024 * GIB;
    if bytes < MIB {
        format!("{} KiB", bytes.div_ceil(KIB))
    } else if bytes < GIB {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    } else if bytes < TIB {
        format!("{:.1} GiB", bytes as f64 / GIB as f64)
    } else {
        format!("{:.1} TiB", bytes as f64 / TIB as f64)
    }
}

/// Estimated backend storage required for a new capture (~1.4 MiB per light per side without
/// debug images, ~3.2 MiB with debug images).
pub fn estimated_capture_bytes(kind: CaptureKind, light_count: usize, debug_images: bool) -> u64 {
    let per_light_kib: u64 = if debug_images { 3_277 } else { 1_434 };
    let views = kind.views().len() as u64;
    per_light_kib
        .saturating_mul(1024)
        .saturating_mul(light_count as u64)
        .saturating_mul(views)
}

pub fn sessions_space_line(
    t: &Translator,
    required_bytes: Option<u64>,
    available_bytes: Option<u64>,
) -> Option<String> {
    match (required_bytes, available_bytes) {
        (Some(required), Some(available)) => Some(t.t_args(
            "sessions-space-both",
            &[
                ("required", size_text(required).into()),
                ("available", size_text(available).into()),
            ],
        )),
        (Some(required), None) => Some(t.t_args(
            "sessions-space-required",
            &[("required", size_text(required).into())],
        )),
        (None, Some(available)) => Some(t.t_args(
            "sessions-space-available",
            &[("available", size_text(available).into())],
        )),
        (None, None) => None,
    }
}

/// What a capture is called: its name, or else when it was made.
pub fn capture_title(name: Option<&str>, date: Option<&str>, id: &str) -> String {
    name.or(date).unwrap_or(id).to_owned()
}

pub fn session_summary(
    t: &Translator,
    kind: Option<CaptureKind>,
    light_count: Option<usize>,
    completed: usize,
    total: usize,
    size: &str,
    state: CaptureSessionState,
) -> String {
    let kind_text = |k| match k {
        CaptureKind::ThreeD => "3D",
        CaptureKind::TwoD => "2D",
    };
    let state_text = match state {
        CaptureSessionState::Active => t.t("sessions-state-active"),
        CaptureSessionState::Inactive => String::new(),
        CaptureSessionState::Damaged => t.t("sessions-state-damaged"),
    };
    let prefix = match (kind, light_count) {
        (Some(k), Some(count)) => t.t_args(
            "sessions-summary-prefix",
            &[("kind", kind_text(k).into()), ("count", count.into())],
        ),
        _ => String::new(),
    };
    let views = t.t_args(
        "sessions-summary-views",
        &[
            ("completed", completed.into()),
            ("total", total.into()),
            ("size", size.into()),
        ],
    );
    format!("{prefix}{views}{state_text}")
}

pub fn review_counts(t: &Translator, found: usize, missing: usize, rejected: usize) -> String {
    t.t_args(
        "review-counts",
        &[
            ("found", found.into()),
            ("missing", missing.into()),
            ("rejected", rejected.into()),
        ],
    )
}

pub fn review_view_heading(t: &Translator, view: CaptureView) -> String {
    t.t_args(
        "review-view-heading",
        &[("view", view_name(t, view).into())],
    )
}

pub fn trunk_heading(t: &Translator, view: CaptureView) -> String {
    t.t_args("trunk-heading", &[("view", view_name(t, view).into())])
}

/// What the positions are centered on, for a 3D session.
pub fn centered_on(t: &Translator, trunk: CaptureTrunkAxes) -> String {
    t.t(match (trunk.x, trunk.z) {
        (true, true) => "result-trunk-both",
        (true, false) => "result-trunk-front-only",
        (false, true) => "result-trunk-side-only",
        (false, false) => "result-trunk-none",
    })
}

/// The heading of a light on the screen of single lights.
pub fn light_heading(t: &Translator, index: usize, count: usize) -> String {
    t.t_args(
        "lights-heading",
        &[
            ("index", index.into()),
            ("last", count.saturating_sub(1).into()),
        ],
    )
}

/// What became of a light: found, rejected, not found or skipped, with the confidence.
pub fn light_state(t: &Translator, light: &CaptureLightDetection) -> String {
    let key = if light.skipped {
        return t.t("lights-skipped");
    } else if light.rejected {
        "lights-rejected"
    } else if light.detected {
        "lights-found"
    } else {
        "lights-not-found"
    };
    let percent = (light.confidence * 100.0).round().clamp(0.0, 100.0) as u32;
    t.t_args(key, &[("confidence", percent.into())])
}

pub fn webview_camera_description(
    t: &Translator,
    width: u32,
    height: u32,
    upload_width: u32,
    upload_height: u32,
    locked: &[String],
    automatic: &[String],
) -> String {
    let mut description = if (width, height) == (upload_width, upload_height) {
        t.t_args(
            "camera-desc-webview",
            &[("width", width.into()), ("height", height.into())],
        )
    } else {
        t.t_args(
            "camera-desc-webview-scaled",
            &[
                ("width", width.into()),
                ("height", height.into()),
                ("uploadWidth", upload_width.into()),
                ("uploadHeight", upload_height.into()),
            ],
        )
    };
    let suffix = match (locked.is_empty(), automatic.is_empty()) {
        (true, _) => t.t("camera-locks-none"),
        (false, true) => t.t_args("camera-locks-all", &[("locked", locked.join(", ").into())]),
        (false, false) => t.t_args(
            "camera-locks-partial",
            &[
                ("locked", locked.join(", ").into()),
                ("automatic", automatic.join(", ").into()),
            ],
        ),
    };
    description.push(' ');
    description.push_str(&suffix);
    description
}

#[cfg(test)]
mod tests {
    use rustmas_configurator_app_bridge::Locale;

    use super::*;

    fn en() -> Translator {
        Translator::default()
    }

    fn pl() -> Translator {
        Translator::new(&Locale::from_code("pl"))
    }

    #[test]
    fn a_single_light_says_what_became_of_it() {
        let mut light = CaptureLightDetection {
            index: 17,
            x: 812,
            y: 433,
            confidence: 0.836,
            detected: true,
            skipped: false,
            rejected: false,
            to_check: false,
        };
        assert_eq!(light_heading(&en(), 17, 500), "Light 17 (0 to 499)");
        assert_eq!(light_state(&en(), &light), "Found (confidence 84%)");
        light.rejected = true;
        assert_eq!(light_state(&en(), &light), "Rejected (confidence 84%)");
        assert_eq!(light_state(&pl(), &light), "Odrzucona (pewność 84%)");
        light.rejected = false;
        light.detected = false;
        light.confidence = 0.12;
        assert_eq!(light_state(&en(), &light), "Not found (confidence 12%)");
        light.skipped = true;
        assert_eq!(light_state(&pl(), &light), "Pominięta: brak zdjęcia");
    }

    #[test]
    fn the_events_of_the_screens_have_words_and_a_level() {
        let (level, text) = event(
            &en(),
            &Event::LightSkipped {
                view: CaptureView::Back,
                index: 4,
            },
        )
        .unwrap();
        assert_eq!(level, Level::Warning);
        assert_eq!(text, "Skipped light 4 of the back view");

        let (level, text) = event(
            &pl(),
            &Event::LightSkipped {
                view: CaptureView::Back,
                index: 4,
            },
        )
        .unwrap();
        assert_eq!(level, Level::Warning);
        assert_eq!(text, "Pominięto lampkę 4 w widoku „tył”");

        assert!(event(&en(), &Event::ProgressEnd).is_none());
        assert!(
            event(
                &pl(),
                &Event::Progress {
                    view: CaptureView::Front,
                    done: 1,
                    total: 2,
                    found: 1
                }
            )
            .is_none()
        );
    }

    #[test]
    fn unknown_counts_are_question_marks() {
        let (_, text) = event(
            &en(),
            &Event::ViewComplete {
                view: CaptureView::Front,
                detected: None,
                light_count: 5,
                skipped: 0,
            },
        )
        .unwrap();
        assert_eq!(
            text,
            "The front view is complete: ? of 5 lights detected, 0 skipped"
        );

        let (_, text) = event(
            &pl(),
            &Event::ViewComplete {
                view: CaptureView::Front,
                detected: None,
                light_count: 5,
                skipped: 0,
            },
        )
        .unwrap();
        assert_eq!(
            text,
            "Widok „przód” jest gotowy: wykryto ? z 5, pominięto 0"
        );
    }

    #[test]
    fn a_2d_session_is_not_aimed_from_a_side() {
        let text = aim(
            &en(),
            &Aim {
                view: CaptureView::Front,
                kind: CaptureKind::TwoD,
                reason: AimReason::Position,
            },
        );
        assert!(text.starts_with("Position the phone to capture the lights, and keep"));
        let text = aim(
            &en(),
            &Aim {
                view: CaptureView::Right,
                kind: CaptureKind::ThreeD,
                reason: AimReason::Position,
            },
        );
        assert!(text.contains("from the right (90 degrees counterclockwise"));

        let text = aim(
            &pl(),
            &Aim {
                view: CaptureView::Front,
                kind: CaptureKind::TwoD,
                reason: AimReason::Position,
            },
        );
        assert!(text.starts_with("Ustaw telefon tak, aby uchwycić lampki, i potem"));
        let text = aim(
            &pl(),
            &Aim {
                view: CaptureView::Right,
                kind: CaptureKind::ThreeD,
                reason: AimReason::Position,
            },
        );
        assert!(text.contains("z prawej strony (90 stopni przeciwnie"));
    }

    #[test]
    fn the_outcome_of_applying_is_told() {
        let response = ReplacePointsResponse {
            point_count: 3,
            animation: AnimationReload::TurnedOff {
                animation_id: "moon".to_owned(),
                reason: "bad".to_owned(),
            },
        };
        let lines = applied(&en(), &response);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("3 now"));
        assert!(lines[1].contains("moon") && lines[1].contains("turned off: bad"));

        let lines = applied(&pl(), &response);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("teraz 3"));
        assert!(lines[1].contains("moon") && lines[1].contains("wyłączona: bad"));
    }

    #[test]
    fn polish_plurals_follow_polish_grammar() {
        let pl = pl();
        assert_eq!(
            positions_summary(&pl, 1, 0),
            "1 lampka ma pozycję, 0 nie ma żadnej."
        );
        assert_eq!(
            positions_summary(&pl, 3, 2),
            "3 lampki mają pozycję, 2 nie mają żadnej."
        );
        assert_eq!(
            positions_summary(&pl, 12, 14),
            "12 lampek ma pozycję, 14 nie ma żadnej."
        );
        assert_eq!(
            positions_summary(&pl, 22, 1),
            "22 lampki mają pozycję, 1 nie ma żadnej."
        );
        assert_eq!(
            session_summary(
                &pl,
                Some(CaptureKind::TwoD),
                Some(1),
                1,
                1,
                "12 KiB",
                CaptureSessionState::Active,
            ),
            "2D, 1 lampka. Nagrano 1 z 1 widoku. 12 KiB zajmuje lampki"
        );
        assert_eq!(
            session_summary(
                &pl,
                Some(CaptureKind::ThreeD),
                Some(500),
                2,
                4,
                "3.5 MiB",
                CaptureSessionState::Inactive,
            ),
            "3D, 500 lampek. Nagrano 2 z 4 widoków. 3.5 MiB "
        );
    }

    #[test]
    fn what_the_tree_is_centered_on_is_told_in_every_case() {
        for t in [en(), pl()] {
            let mut texts: Vec<String> =
                [(true, true), (true, false), (false, true), (false, false)]
                    .map(|(x, z)| centered_on(&t, CaptureTrunkAxes { x, z }))
                    .into();
            assert!(texts.iter().all(|text| !text.starts_with("result-")));
            texts.sort();
            texts.dedup();
            assert_eq!(texts.len(), 4);
        }
    }

    #[test]
    fn missing_views_message_is_localized() {
        let three = [CaptureView::Right, CaptureView::Back, CaptureView::Left];
        assert_eq!(
            missing_views(&en(), &three),
            "The positions cannot be computed yet: missing completed views: right, back, left"
        );
        assert_eq!(
            missing_views(&pl(), &three),
            "Nie można jeszcze obliczyć pozycji: brakuje ukończonych widoków: prawa strona, tył, lewa strona"
        );
        assert_eq!(
            missing_views(&pl(), &[CaptureView::Front]),
            "Nie można jeszcze obliczyć pozycji: brakuje ukończonego widoku: przód"
        );
    }

    #[test]
    fn duration_and_timing_lines_are_formatted() {
        assert_eq!(duration(0), "00:00");
        assert_eq!(duration(5), "00:05");
        assert_eq!(duration(65), "01:05");
        assert_eq!(duration(3661), "1:01:01");

        assert_eq!(elapsed_line(&en(), 75), "Elapsed: 01:15");
        assert_eq!(elapsed_line(&pl(), 75), "Czas: 01:15");
        assert_eq!(eta_line(&en(), None), "ETA: --:--");
        assert_eq!(eta_line(&en(), Some(125)), "ETA: 02:05");
        assert_eq!(eta_line(&pl(), None), "Pozostało: --:--");
        assert_eq!(eta_line(&pl(), Some(125)), "Pozostało: 02:05");
    }

    #[test]
    fn progress_side_and_counts_are_formatted() {
        assert_eq!(
            progress_side(&en(), CaptureKind::ThreeD, CaptureView::Right),
            "Right (2 of 4)"
        );
        assert_eq!(
            progress_side(&pl(), CaptureKind::ThreeD, CaptureView::Back),
            "Tył (3 z 4)"
        );
        assert_eq!(
            progress_side(&en(), CaptureKind::TwoD, CaptureView::Front),
            "Front"
        );
        assert_eq!(
            progress_counts(&en(), 12, 500, 11),
            "Light 12 of 500, 11 found"
        );
        assert_eq!(
            progress_counts(&pl(), 12, 500, 11),
            "Lampka 12 z 500, wykryto 11"
        );
    }

    #[test]
    fn webview_camera_description_is_compact() {
        assert_eq!(
            webview_camera_description(&en(), 3840, 2160, 1920, 1080, &[], &[]),
            "3840×2160 → 1920×1080 · all auto"
        );
        assert_eq!(
            webview_camera_description(
                &pl(),
                1920,
                1080,
                1920,
                1080,
                &["ekspozycja".to_owned()],
                &["ostrość".to_owned()],
            ),
            "1920×1080 · zablokowane: ekspozycja · auto: ostrość"
        );
    }

    #[test]
    fn size_and_space_estimate_are_formatted() {
        assert_eq!(size_text(12 * 1024), "12 KiB");
        assert_eq!(
            size_text(estimated_capture_bytes(CaptureKind::TwoD, 1, false)),
            "1.4 MiB"
        );
        assert_eq!(
            size_text(estimated_capture_bytes(CaptureKind::TwoD, 1, true)),
            "3.2 MiB"
        );
        let three_d_debug = estimated_capture_bytes(CaptureKind::ThreeD, 500, true);
        assert_eq!(size_text(three_d_debug), "6.3 GiB");
        assert_eq!(
            sessions_space_line(&en(), Some(three_d_debug), Some(20 * 1024 * 1024 * 1024)),
            Some("Estimated space: 6.3 GiB (20.0 GiB available)".to_owned())
        );
        assert_eq!(
            sessions_space_line(&pl(), Some(three_d_debug), Some(20 * 1024 * 1024 * 1024)),
            Some("Szacowane miejsce: 6.3 GiB (dostępne 20.0 GiB)".to_owned())
        );
        assert_eq!(
            sessions_space_line(&en(), None, Some(5 * 1024 * 1024 * 1024)),
            Some("Available space: 5.0 GiB".to_owned())
        );
        assert_eq!(sessions_space_line(&en(), None, None), None);
    }

    #[test]
    fn a_capture_is_called_by_its_name_or_its_date() {
        let date = "25 December 2026 at 10:00";
        assert_eq!(capture_title(Some("Hall"), Some(date), "1"), "Hall");
        assert_eq!(capture_title(None, Some(date), "1"), date);
        assert_eq!(capture_title(None, None, "1"), "1");
    }
}
