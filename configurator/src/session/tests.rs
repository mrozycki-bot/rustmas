//! The end of a capture: saving and applying the result, and the commands which don't capture,
//! against the stand-in for the backend of the driver.

use std::time::Duration;

use rustmas_capture_driver::{
    Aim, Answer, CameraInfo, Event, Level, Question, Rig, Shot, Stop,
    testing::{FakeBackend, FakeRig, Fault, Test, foreign_session},
};
use tokio::time::Instant;
use url::Url;
use webapi_model::capture::{CaptureKind, CenterPointsRequest};

use super::*;
use crate::{
    commands::{center, delete_session},
    console::Ui,
    output::tests::TestDir,
    wording,
};

/// The fake camera, which says what happens through the words of the terminal.
struct TestRig {
    fake: FakeRig,
    ui: SharedUi,
    context: wording::Context,
}

impl Rig for TestRig {
    async fn open_camera(&mut self) -> Result<CameraInfo, String> {
        self.fake.open_camera().await
    }

    async fn take_picture(&mut self, not_before: Instant) -> Result<Shot, String> {
        self.fake.take_picture(not_before).await
    }

    async fn aim(&mut self, request: Aim) -> Result<(), String> {
        self.fake.aim(request).await
    }

    async fn ask(&mut self, question: Question) -> Result<Answer, String> {
        self.fake.ask(question).await
    }

    fn report(&mut self, event: Event) {
        if let Event::SessionKnown { session } = &event {
            self.context.session = Some(session.clone());
        }
        if let Some(words) = wording::event(&self.context, &event) {
            match event.level() {
                Level::Info => self.ui.borrow_mut().say(words),
                Level::Warning => self.ui.borrow_mut().warn(words),
            }
        }
        self.fake.report(event);
    }
}

struct Run {
    test: Test,
    options: Options,
    dir: TestDir,
}

impl Run {
    fn new(apply: bool) -> Self {
        let test = Test::new(CaptureKind::TwoD, 2);
        let dir = TestDir::new();
        let output = dir.0.join("lights.csv");
        test.world().output = output.clone();
        let options = Options {
            capture: test.options.clone(),
            output,
            apply,
            server: Url::parse(DEFAULT_SERVER).unwrap(),
        };
        Self { test, options, dir }
    }

    /// Captures and saves, and returns the outcome with everything which has been said.
    async fn run(&self) -> (Result<(), Stop>, String) {
        let ui = SharedUi::default();
        let rig = TestRig {
            fake: FakeRig(self.test.world.clone()),
            ui: ui.clone(),
            context: wording::Context {
                server: self.options.server.clone(),
                session: None,
            },
        };
        let mut capture = self.test.capture(rig);
        let outcome = tokio::time::timeout(
            Duration::from_secs(24 * 60 * 60),
            run(&mut capture, &self.options, &ui),
        )
        .await
        .expect("capturing ends");
        let said = ui.borrow().messages.join("\n");
        (outcome, said)
    }
}

#[tokio::test(start_paused = true)]
async fn the_result_is_written_and_the_way_to_apply_it_is_told() {
    let run = Run::new(false);

    let (outcome, said) = run.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(std::fs::read(&run.options.output).unwrap(), b"1,2,3\n");
    assert_eq!(run.test.world().applied, 0);
    assert!(said.contains("apply --session 1"), "{said}");
    assert!(said.contains("Session ID: 1"), "{said}");
    assert!(
        said.contains("The front view is complete: 2 of 2"),
        "{said}"
    );
    assert!(!said.contains("Warning"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn the_result_is_applied_before_the_output_is_written() {
    for existing in [None, Some("old\n")] {
        let run = Run::new(true);
        if let Some(content) = existing {
            std::fs::write(&run.options.output, content).unwrap();
        }

        let (outcome, said) = run.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        assert_eq!(
            run.test.world().output_at_apply,
            existing.map(|content| content.as_bytes().to_vec())
        );
        assert_eq!(std::fs::read(&run.options.output).unwrap(), b"1,2,3\n");
        let files = run.dir.files();
        match existing {
            None => assert_eq!(files, ["lights.csv"]),
            Some(content) => {
                assert_eq!(files.len(), 2, "{files:?}");
                let backup = run.dir.0.join(&files[0]);
                assert_eq!(std::fs::read_to_string(&backup).unwrap(), content);
                assert!(said.contains(&files[0]), "{said}");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn both_a_failure_to_apply_and_to_write_are_told() {
    let run = Run::new(true);
    run.test.fault("apply", 1, Fault::Refused(500));
    // The output turns into something which cannot be written.
    run.test.world().on_preview = Some(|world| std::fs::create_dir(&world.output).unwrap());

    let (outcome, said) = run.run().await;

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{said}");
    };
    assert!(reason.contains("cannot apply"), "{reason}");
    assert!(reason.contains("is a directory"), "{reason}");
}

#[tokio::test(start_paused = true)]
async fn the_result_is_applied_when_asked_for() {
    let run = Run::new(true);
    run.test.fault("apply", 1, Fault::Lost);

    let (outcome, said) = run.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(run.test.world().applied, 2);
    assert!(run.options.output.exists());
    assert!(said.contains("backup.csv"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn the_result_is_written_even_if_applying_fails() {
    let run = Run::new(true);
    run.test.fault("apply", 1, Fault::Refused(500));

    let (outcome, said) = run.run().await;

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{said}");
    };
    assert!(
        reason.contains("Try again with `apply --session 1`"),
        "{reason}"
    );
    assert!(run.options.output.exists());
}

#[tokio::test(start_paused = true)]
async fn a_failure_is_told_with_the_way_to_resume() {
    let run = Run::new(false);
    run.test.world().controller_down = true;

    let (outcome, said) = run.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
    assert!(said.contains("Session ID: 1"), "{said}");
    assert!(
        said.contains("rustmas-configurator capture2d --session 1`"),
        "{said}"
    );
    assert!(!run.options.output.exists());
}

#[tokio::test(start_paused = true)]
async fn a_backend_without_light_endpoints_is_warned_about_once() {
    let run = Run::new(false);
    run.test.world().physical_endpoints = 0;

    let (outcome, said) = run.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(
        said.matches("Warning: The backend has no physical light endpoints")
            .count(),
        1,
        "{said}"
    );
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
