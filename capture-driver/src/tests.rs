//! The capture against a stand-in for the backend, which follows `webapi/CAPTURE_API.md`, and for
//! the camera and its operator: see [`crate::testing`].

use std::{collections::BTreeSet, time::Duration};

use tokio::time::{Instant, sleep};

use webapi_model::capture::{CaptureKind, CapturePicture, CaptureStep, CaptureView};

use crate::{
    capture::{Stop, successor},
    testing::*,
    types::{AimReason, Level, Options},
};

#[tokio::test(start_paused = true)]
async fn a_3d_capture_goes_through_all_views() {
    let test = Test::new(CaptureKind::ThreeD, 3);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().previews, 4);
    assert_eq!(test.world().questions, 0);
    assert_eq!(test.world().applied, 0);
    for view in ["Front", "Right", "Back", "Left"] {
        assert!(
            said.contains(&format!(
                "ViewComplete {{ view: {view}, detected: Some(3), light_count: 3, skipped: 0 }}"
            )),
            "{said}"
        );
    }
    assert!(
        test.world().events.iter().all(|e| e.level() == Level::Info),
        "{said}"
    );
}

#[tokio::test(start_paused = true)]
async fn lost_and_dropped_requests_never_move_a_picture_to_another_step() {
    for request in [
        "off",
        "on",
        "reference",
        "status",
        "activate",
        "aim",
        "start",
        "list",
        "release",
        "result",
    ] {
        for fault in [Fault::Lost, Fault::Dropped] {
            let test = Test::new(CaptureKind::TwoD, 3);
            test.fault(request, 1, fault.clone());
            if request == "status" {
                // Status requests of a capture without trouble are rare, so cause one.
                test.fault("off", 2, Fault::Lost);
            }

            let (outcome, said) = test.run().await;

            assert_eq!(outcome, Ok(()), "{request} {fault:?}: {said}");
            test.assert_complete(1);
            assert_eq!(test.world().questions, 0, "{request} {fault:?}: {said}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_restart_an_idle_timeout_and_refusals_continue_the_same_attempt() {
    for fault in [
        Fault::Restart,
        Fault::Expire,
        Fault::Refused(409),
        Fault::Refused(500),
        Fault::Refused(400),
        Fault::Outage(Duration::from_secs(20 * 60)),
    ] {
        for (request, number) in [("off", 2), ("on", 3), ("reference", 1)] {
            let test = Test::new(CaptureKind::TwoD, 4);
            test.fault(request, number, fault.clone());

            let (outcome, said) = test.run().await;

            assert_eq!(outcome, Ok(()), "{request} {fault:?}: {said}");
            test.assert_complete(1);
            assert_eq!(test.world().questions, 0, "{request} {fault:?}: {said}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_idle_timeout_may_run_out_during_the_preview() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().on_preview = Some(World::lose_lights);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    // Taken again before starting.
    assert_eq!(test.world().calls["start"], 1);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_start_uses_the_attempt_it_has_created() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("start", 1, Fault::Lost);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
}

#[tokio::test(start_paused = true)]
async fn an_earlier_unfinished_attempt_is_never_taken_for_a_new_one() {
    for fault in [Fault::Dropped, Fault::Refused(409), Fault::Restart] {
        let mut test = Test::new(CaptureKind::TwoD, 3);
        test.fault("on", 2, Fault::Cancel);
        assert_eq!(test.run().await.0, Err(Stop::Interrupted));
        test.resume();
        test.fault("start", 2, fault.clone());

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{fault:?}: {said}");
        let attempts = test.attempts(CaptureView::Front);
        assert_eq!(attempts.len(), 2, "{fault:?}");
        assert_ne!(attempts[0].step, CaptureStep::Complete);
        assert_eq!(attempts[1].step, CaptureStep::Complete);
    }
}

#[tokio::test(start_paused = true)]
async fn an_attempt_replaced_by_another_client_is_started_again_after_asking() {
    let test = Test::new(CaptureKind::TwoD, 3);
    test.fault("on", 2, Fault::Replaced);
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.world().questions, 1);
    assert_eq!(test.world().previews, 2);
    let attempts = test.attempts(CaptureView::Front);
    assert_eq!(attempts.len(), 3);
    assert_eq!(attempts[2].step, CaptureStep::Complete);
}

#[tokio::test(start_paused = true)]
async fn a_light_whose_on_step_cannot_be_shown_is_skipped_after_three_attempts() {
    let test = Test::new(CaptureKind::TwoD, 3);
    test.world().broken_frames.push(Lights::Single(1));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls["sync"], 3);
    assert_eq!(test.world().calls["skip"], 1);
    assert_eq!(
        test.attempts(CaptureView::Front)[0].skipped,
        BTreeSet::from([1])
    );
    assert!(
        said.contains("detected: Some(2), light_count: 3, skipped: 1"),
        "{said}"
    );
    assert!(
        said.contains("SkippedLights { view: Front, lights: Ok([1]) }"),
        "{said}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_light_which_works_on_the_third_attempt_is_not_skipped() {
    let test = Test::new(CaptureKind::TwoD, 2);
    // The upload of the off picture leaves the lights not ready.
    test.world().broken_frames.push(Lights::Single(0));
    test.fault("sync", 1, Fault::Refused(503));
    test.fault("sync", 2, Fault::Refused(503));
    let world = test.world.clone();
    let repair = async move {
        when(&world, |world| world.calls.get("sync") == Some(&2)).await;
        world.borrow_mut().broken_frames.clear();
    };

    let (_, (outcome, said)) = tokio::join!(repair, test.run());

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn an_unreachable_backend_does_not_count_against_a_light() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().broken_frames.push(Lights::Single(0));
    test.fault("sync", 1, Fault::Dropped);
    test.fault("sync", 2, Fault::Restart);
    test.fault("sync", 3, Fault::Dropped);
    let world = test.world.clone();
    let repair = async move {
        when(&world, |world| world.calls.get("sync") >= Some(&5)).await;
        world.borrow_mut().broken_frames.clear();
    };

    let (_, (outcome, said)) = tokio::join!(repair, test.run());

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn lights_which_cannot_be_set_for_other_steps_are_for_the_user_to_check() {
    for broken in [Lights::Off, Lights::All] {
        let test = Test::new(CaptureKind::TwoD, 2);
        // Aiming shows all lights too, so break them only after the preview.
        test.world().on_preview = Some(match broken {
            Lights::Off => |world: &mut World| world.broken_frames.push(Lights::Off),
            _ => |world: &mut World| world.broken_frames.push(Lights::All),
        });
        test.world()
            .answers
            .push_back(("", |world| world.broken_frames.clear()));

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{broken:?}: {said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 1, "{broken:?}: {said}");
        assert_eq!(test.world().calls.get("skip"), None);
        assert!(said.contains("Confirm(LightsCannotBeSet"), "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn dead_lights_stop_the_capture_after_at_most_one_skip() {
    let test = Test::new(CaptureKind::TwoD, 5);
    test.fault("off", 2, Fault::Cancel);
    // Interrupting is only a way to run something in the middle.
    assert_eq!(test.run().await.0, Err(Stop::Interrupted));
    let mut test = test;
    test.resume();
    let world = test.world.clone();
    let break_lights = async move {
        when(&world, |world| world.calls.get("off") == Some(&4)).await;
        world.borrow_mut().controller_down = true;
    };

    let (_, (outcome, said)) = tokio::join!(break_lights, test.run());

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{outcome:?}: {said}");
    };
    assert!(reason.contains("standard input is closed"), "{reason}");
    let attempts = test.attempts(CaptureView::Front);
    assert!(attempts[1].skipped.len() <= 1, "{said}");
    assert_eq!(test.world().active, None, "the lights are released");
    assert!(said.contains("SessionKnown { session: \"1\" }"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn lights_which_are_down_from_the_start_are_reported() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().controller_down = true;

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
    assert!(said.contains("LightsCannotTurnOn"), "{said}");
    assert!(said.contains("SessionKnown { session: \"1\" }"), "{said}");
    assert_eq!(test.world().active, None);
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_in_the_middle_releases_the_lights_and_the_session_can_be_resumed() {
    let mut test = Test::new(CaptureKind::ThreeD, 3);
    // In the middle of the second view.
    test.fault("on", 5, Fault::Cancel);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None);
    assert!(said.contains("SessionKnown { session: \"1\" }"), "{said}");

    test.resume();
    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("ViewAlreadyComplete { view: Front"), "{said}");
    assert_eq!(test.attempts(CaptureView::Front).len(), 1);
    let right = test.attempts(CaptureView::Right);
    assert_eq!(right.len(), 2);
    assert_eq!(right[1].step, CaptureStep::Complete);
    assert_eq!(test.attempts(CaptureView::Left).len(), 1);
    assert_eq!(test.world().violations, Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_during_the_preview_releases_the_lights() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().on_preview = Some(|world| {
        let _ = world.interrupt.send(true);
    });

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None);
    assert_eq!(test.world().calls.get("start"), None);
    assert!(said.contains("SessionKnown { session: \"1\" }"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_while_waiting_for_an_answer_releases_the_lights() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().controller_down = true;
    test.world().silent = true;
    let world = test.world.clone();
    let press = async move {
        when(&world, |world| world.questions == 1).await;
        sleep(Duration::from_secs(5)).await;
        let _ = world.borrow().interrupt.send(true);
    };

    let (_, (outcome, said)) = tokio::join!(press, test.run());

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None);
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_while_the_backend_is_unreachable_stops() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("on", 1, Fault::Outage(Duration::from_secs(1_000_000)));
    let world = test.world.clone();
    let press = async move {
        sleep(Duration::from_secs(600)).await;
        let _ = world.borrow().interrupt.send(true);
    };

    let (_, (outcome, said)) = tokio::join!(press, test.run());

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert!(said.contains("CouldNotRelease"), "{said}");
    assert!(said.contains("OutageContinues"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn resuming_skips_complete_views_unless_they_are_to_be_redone() {
    let mut test = Test::new(CaptureKind::ThreeD, 2);
    assert_eq!(test.run().await.0, Ok(()));
    test.resume();
    let openings = test.world().camera_openings;

    // Nothing to capture: only the result.
    let (outcome, said) = test.run().await;
    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.world().camera_openings, openings);
    assert_eq!(test.world().previews, 4);

    test.options.redo = vec![CaptureView::Back, CaptureView::Left];
    // Stopped while redoing the first of the two.
    test.fault("on", 9, Fault::Cancel);
    let (outcome, said) = test.run().await;
    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    // The one which hasn't been started is still to be asked for.
    assert_eq!(test.world().redo_pending, [CaptureView::Left], "{said}");

    test.resume();
    test.options.redo = vec![CaptureView::Left];
    let (outcome, said) = test.run().await;
    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("UnfinishedViewRedone"), "{said}");
    for (view, attempts) in [
        (CaptureView::Front, 1),
        (CaptureView::Right, 1),
        (CaptureView::Back, 3),
        (CaptureView::Left, 2),
    ] {
        let found = test.attempts(view);
        assert_eq!(found.len(), attempts, "{view}");
        assert_eq!(found.last().unwrap().step, CaptureStep::Complete, "{view}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_is_resumed_only_by_the_matching_command() {
    let mut test = Test::new(CaptureKind::TwoD, 2);
    assert_eq!(test.run().await.0, Ok(()));
    test.resume();
    let activations = test.world().calls["activate"];

    for change in [
        |options: &mut Options| options.kind = CaptureKind::ThreeD,
        |options: &mut Options| options.light_count = Some(3),
        |options: &mut Options| options.redo = vec![CaptureView::Back],
        |options: &mut Options| options.session = Some("9".to_owned()),
    ] {
        let before = test.options.clone();
        change(&mut test.options);

        let (outcome, said) = test.run().await;

        assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
        assert_eq!(test.world().calls["activate"], activations);
        test.options = before;
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_created_by_a_request_without_an_answer_is_used() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("create", 1, Fault::Lost);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert!(said.contains("SessionRecovered"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_during_a_create_whose_answer_is_lost_still_releases() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("create", 1, Fault::Lost);
    let world = test.world.clone();
    let press = async move {
        when(&world, |world| world.calls.get("create") == Some(&1)).await;
        let _ = world.borrow().interrupt.send(true);
    };

    let (_, (outcome, said)) = tokio::join!(press, test.run());

    assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
    assert_eq!(test.world().active, None, "{said}");
    assert!(said.contains("SessionKnown { session: \"1\" }"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_session_created_before_a_restart_is_used_although_inactive() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("create", 1, Fault::Lost);
    test.fault("list", 2, Fault::Restart);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
}

#[tokio::test(start_paused = true)]
async fn another_active_session_prevents_creating_one() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().active = Some("7".to_owned());

    let (outcome, said) = test.run().await;

    let Err(Stop::Failed(reason)) = outcome else {
        panic!("{said}");
    };
    assert!(
        reason.contains("another capture session is active"),
        "{reason}"
    );
    assert_eq!(test.world().active.as_deref(), Some("7"));
}

#[tokio::test(start_paused = true)]
async fn camera_failures_are_retried_then_the_camera_is_reopened_and_confirmed() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // The fourth picture, the on picture of light 1, fails seven times.
    test.world().camera_failures = [false, false, false].into_iter().chain([true; 7]).collect();
    // Quickly, so that the off picture isn't old.
    test.world().preview_takes = Duration::from_secs(5);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    // At first, and after three failures twice.
    assert_eq!(test.world().camera_openings, 3);
    // The preview before the view, and after each reopening.
    assert_eq!(test.world().previews, 3);
    assert_eq!(test.world().questions, 0);
    // The off picture from before is not compared with.
    assert_eq!(test.world().retakes, [(CaptureView::Front, 1, 1)]);
    assert!(
        test.world()
            .aimed
            .iter()
            .any(|aim| aim.reason == AimReason::CameraReopened),
        "{said}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_camera_reopened_before_any_off_picture_is_confirmed_too() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().camera_failures = [true; 3].into();

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().previews, 2);
    assert_eq!(test.world().retakes, []);
}

#[tokio::test(start_paused = true)]
async fn a_camera_which_cannot_be_opened_again_is_for_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().camera_failures = [false, true, true, true].into();
    test.world().open_failures = 3;
    test.world().answers.push_back(("", World::lose_lights));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
    assert_eq!(test.world().camera_openings, 5);
    assert_eq!(test.world().previews, 2);
}

#[tokio::test(start_paused = true)]
async fn another_picture_size_after_reopening_ends_the_attempt() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // The third picture fails, and another camera is found.
    test.world().camera_failures = [false, false, true, true, true].into();
    test.world().sizes_after_opening = [(1280, 720), SIZE].into();
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("now delivers 1280x720 pictures"), "{said}");
    assert!(said.contains("CameraChanged"), "{said}");
    let attempts = test.attempts(CaptureView::Front);
    assert_eq!(attempts.len(), 2);
    assert_ne!(attempts[0].step, CaptureStep::Complete);
    assert_eq!(attempts[1].step, CaptureStep::Complete);
    // Nothing of the other camera was uploaded, and the camera was opened again after asking.
    assert_eq!(
        test.world()
            .accepted
            .iter()
            .filter(|(_, attempt, _)| *attempt == 1)
            .count(),
        2
    );
    assert_eq!(test.world().camera_openings, 3);
    assert_eq!(test.world().questions, 1);
}

#[tokio::test(start_paused = true)]
async fn another_picture_size_without_reopening_ends_the_attempt_too() {
    let test = Test::new(CaptureKind::TwoD, 3);
    test.world().frame_sizes = [SIZE, SIZE, (1080, 1920)].into();
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(test.attempts(CaptureView::Front).len(), 2);
    assert_eq!(
        test.world()
            .accepted
            .iter()
            .filter(|(_, attempt, _)| *attempt == 1)
            .count(),
        2
    );
}

#[tokio::test(start_paused = true)]
async fn pictures_of_a_light_which_are_too_far_apart_are_taken_again() {
    for (delay, retaken) in [(59, false), (61, true)] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.world().shot_delays = [Duration::ZERO, Duration::from_secs(delay)].into();

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        test.assert_complete(1);
        let expected: &[_] = if retaken {
            &[(CaptureView::Front, 1, 0)]
        } else {
            &[]
        };
        assert_eq!(test.world().retakes, expected, "{delay}: {said}");
        assert_eq!(test.world().questions, 0);
    }
}

#[tokio::test(start_paused = true)]
async fn an_outage_between_the_pictures_of_a_light_has_them_taken_again() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("on", 1, Fault::Outage(Duration::from_secs(120)));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().retakes, [(CaptureView::Front, 1, 0)]);
}

#[tokio::test(start_paused = true)]
async fn a_retake_without_an_answer_is_repeated() {
    for fault in [
        Fault::Lost,
        Fault::Dropped,
        Fault::Expire,
        Fault::Refused(409),
    ] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.world().shot_delays = [Duration::ZERO, Duration::from_secs(61)].into();
        test.fault("retake", 1, fault.clone());

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{fault:?}: {said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 0, "{fault:?}: {said}");
    }
}

#[tokio::test(start_paused = true)]
async fn pictures_which_are_always_too_far_apart_end_up_with_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    let slow = [Duration::ZERO, Duration::from_secs(61)];
    test.world().shot_delays = slow.repeat(4).into();
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
    assert_eq!(test.world().retakes.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn retaking_does_not_start_over_the_failures_to_turn_a_light_on() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().broken_frames.push(Lights::Single(0));
    // Works on the second sync, but by then more than a minute has passed.
    test.fault(
        "sync",
        2,
        Fault::Before(|world| world.broken_frames.clear()),
    );
    test.world().shot_delays = [Duration::ZERO, Duration::from_secs(61)].into();
    test.fault(
        "retake",
        1,
        Fault::Before(|world| world.broken_frames.push(Lights::Single(0))),
    );

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().retakes, [(CaptureView::Front, 1, 0)]);
    // One failure before it worked, and two more.
    assert_eq!(test.world().calls["sync"], 4, "{said}");
    assert_eq!(
        test.attempts(CaptureView::Front)[0].skipped,
        BTreeSet::from([0])
    );
}

#[tokio::test(start_paused = true)]
async fn every_light_has_its_own_attempts_to_be_turned_on() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world()
        .broken_frames
        .extend([Lights::Single(0), Lights::Single(1)]);
    // Both work on their third sync.
    test.fault(
        "sync",
        3,
        Fault::Before(|world| world.broken_frames.retain(|&f| f != Lights::Single(0))),
    );
    test.fault(
        "sync",
        6,
        Fault::Before(|world| world.broken_frames.clear()),
    );

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn failures_to_set_the_lights_are_forgotten_once_they_work() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for (off, syncs) in [(1, [1, 2]), (2, [4, 5])] {
        test.fault("off", off, Fault::Expire);
        for sync in syncs {
            test.fault("sync", sync, Fault::Refused(503));
        }
    }

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 0, "{said}");
}

#[tokio::test(start_paused = true)]
async fn failures_to_set_the_lights_are_forgotten_with_the_step() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("off", 1, Fault::Expire);
    test.fault("sync", 1, Fault::Refused(503));
    test.fault("sync", 2, Fault::Refused(503));
    // Everything from here on is learnt from the status.
    test.fault("sync", 3, Fault::Lost);
    test.fault("off", 2, Fault::Lost);
    test.fault("on", 1, Fault::Lost);
    test.fault("off", 3, Fault::Expire);
    test.fault("sync", 4, Fault::Refused(503));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 0, "{said}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_which_does_not_follow_has_the_state_read_again() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // Something else skips the next light.
    test.world().after_on = Some(|world, response| {
        let view = CaptureView::Front;
        let attempt = world.current("1", view).unwrap();
        attempt.skipped.insert(1);
        *response = world.advance(
            "1",
            view,
            CaptureStep::Light {
                index: 2,
                picture: CapturePicture::Off,
            },
            None,
        );
    });

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    let log = test.world().log.clone();
    let on = log.iter().position(|&request| request == "on").unwrap();
    assert_eq!(log[on + 1], "status", "{log:?}");
}

#[tokio::test(start_paused = true)]
async fn another_view_started_by_something_else_ends_the_attempt() {
    let test = Test::new(CaptureKind::ThreeD, 2);
    test.fault(
        "on",
        1,
        Fault::Before(|world| world.start_elsewhere("1", CaptureView::Back)),
    );
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert!(said.contains("isn't being captured anymore"), "{said}");
    assert_eq!(test.world().questions, 1, "{said}");
    assert_eq!(test.attempts(CaptureView::Front).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_started_attempt_is_used_only_while_it_is_the_current_one() {
    for (view, lost) in [
        (CaptureView::Back, true),
        (CaptureView::Back, false),
        (CaptureView::Front, false),
    ] {
        let test = Test::new(CaptureKind::ThreeD, 2);
        test.fault("start", 1, Fault::Overtaken { view, lost });

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{view} {lost}: {said}");
        assert_eq!(test.world().questions, 0, "{view} {lost}: {said}");
        let front = test.attempts(CaptureView::Front);
        // Ours is the one started afterwards, never one which something else has started.
        let ours = front.len() as u32;
        let expected = if view == CaptureView::Front { 3 } else { 2 };
        assert_eq!(ours, expected, "{view} {lost}: {said}");
        assert!(
            test.world()
                .accepted
                .iter()
                .filter(|(v, ..)| *v == CaptureView::Front)
                .all(|(_, attempt, _)| *attempt == ours),
            "{view} {lost}: {said}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn conflicts_which_do_not_go_away_end_up_with_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=8 {
        test.fault("off", number, Fault::Refused(409));
    }
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1, "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_light_is_not_offered_for_skipping_when_the_backend_fails() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=3 {
        test.fault("on", number, Fault::Refused(500));
    }
    test.world().answers.push_back(("s", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert!(!said.contains("type s"), "{said}");
    assert_eq!(test.world().calls.get("skip"), None);
}

#[tokio::test(start_paused = true)]
async fn a_picture_which_is_too_large_is_for_the_user_and_the_attempt_goes_on() {
    for request in ["off", "on", "reference"] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.fault(request, 1, Fault::Refused(413));
        test.world().answers.push_back(("", |_| {}));

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{request}: {said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 1, "{request}: {said}");
        assert!(said.contains("client_max_body_size"), "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_on_its_way_is_waited_for_after_ctrl_c_but_not_forever() {
    for (takes, arrives) in [(10, true), (3600, false)] {
        let test = Test::new(CaptureKind::TwoD, 2);
        test.fault("off", 2, Fault::Slow(Duration::from_secs(takes)));
        let world = test.world.clone();
        let press = async move {
            when(&world, |world| world.calls.get("off") == Some(&2)).await;
            sleep(Duration::from_secs(1)).await;
            let _ = world.borrow().interrupt.send(true);
            Instant::now()
        };

        let (pressed, (outcome, said)) = tokio::join!(press, test.run());

        assert_eq!(outcome, Err(Stop::Interrupted), "{said}");
        assert_eq!(test.world().active, None);
        assert!(pressed.elapsed() < Duration::from_secs(60));
        let offs = test
            .world()
            .accepted
            .iter()
            .filter(|(.., step)| {
                matches!(
                    step,
                    CaptureStep::Light {
                        picture: CapturePicture::Off,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(offs, if arrives { 2 } else { 1 }, "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_camera_which_cannot_be_opened_leaves_no_session_behind() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().open_failures = usize::MAX;

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
    assert!(test.world().sessions.is_empty());
    assert_eq!(test.world().calls.get("create"), None);
}

#[tokio::test(start_paused = true)]
async fn only_a_session_which_may_be_ours_is_adopted() {
    type Foreign = fn(&mut World);
    let appear: [(&str, Option<Foreign>); 3] = [
        ("there before", None),
        (
            "started",
            Some(|world| {
                let step = CaptureStep::Light {
                    index: 1,
                    picture: CapturePicture::Off,
                };
                foreign_session(world, "0", Some(step));
            }),
        ),
        (
            "complete",
            Some(|world| foreign_session(world, "0", Some(CaptureStep::Complete))),
        ),
    ];
    for (name, appears) in appear {
        let test = Test::new(CaptureKind::TwoD, 2);
        match appears {
            // Our request to create one doesn't arrive.
            None => {
                foreign_session(&mut test.world(), "0", None);
                test.fault("create", 1, Fault::Dropped);
            }
            Some(appears) => test.fault("create", 1, Fault::Instead(appears)),
        }

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{name}: {said}");
        assert!(!said.contains("SessionRecovered"), "{name}: {said}");
        assert!(
            said.contains("SessionKnown { session: \"2\" }"),
            "{name}: {said}"
        );
        let world = test.world();
        assert_eq!(world.sessions.len(), 2);
        assert!(
            world.sessions["0"]
                .views
                .values()
                .all(|attempts| attempts.len() == 1),
            "{name}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_picture_which_keeps_being_refused_can_be_retried_or_its_light_skipped() {
    for (answer, skipped) in [("", false), ("s", true)] {
        let test = Test::new(CaptureKind::TwoD, 3);
        for number in 2..=4 {
            test.fault("on", number, Fault::Refused(422));
        }
        test.world().answers.push_back((answer, |_| {}));

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        test.assert_complete(1);
        assert_eq!(test.world().questions, 1);
        let expected: BTreeSet<usize> = skipped.then_some(1).into_iter().collect();
        assert_eq!(test.attempts(CaptureView::Front)[0].skipped, expected);
        // The user may have changed something, so the off picture is taken again.
        let retakes: &[_] = if skipped {
            &[]
        } else {
            &[(CaptureView::Front, 1, 1)]
        };
        assert_eq!(test.world().retakes, retakes, "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_backend_which_keeps_failing_is_for_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=3 {
        test.fault("off", number, Fault::Refused(500));
    }
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
}

#[tokio::test(start_paused = true)]
async fn uploads_which_never_get_an_answer_end_up_with_the_user() {
    let test = Test::new(CaptureKind::TwoD, 2);
    for number in 1..=10 {
        test.fault("off", number, Fault::Dropped);
    }
    test.world().answers.push_back(("", |_| {}));

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert_eq!(test.world().questions, 1);
}

#[tokio::test(start_paused = true)]
async fn a_deleted_session_ends_the_capture() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.fault("on", 1, Fault::Refused(404));

    let (outcome, said) = test.run().await;

    assert!(matches!(outcome, Err(Stop::Failed(_))), "{said}");
}

#[tokio::test(start_paused = true)]
async fn a_backend_without_light_endpoints_is_warned_about() {
    let test = Test::new(CaptureKind::TwoD, 1);
    test.world().physical_endpoints = 0;

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    assert_eq!(said.matches("NoPhysicalEndpoints").count(), 1, "{said}");
}

#[test]
fn the_steps_follow_each_other() {
    let light = |index, picture| CaptureStep::Light { index, picture };
    assert_eq!(
        successor(light(0, CapturePicture::Off), 2),
        light(0, CapturePicture::On)
    );
    assert_eq!(
        successor(light(0, CapturePicture::On), 2),
        light(1, CapturePicture::Off)
    );
    assert_eq!(
        successor(light(1, CapturePicture::On), 2),
        CaptureStep::Reference
    );
    assert_eq!(successor(CaptureStep::Reference, 2), CaptureStep::Complete);
}

#[tokio::test(start_paused = true)]
async fn next_picture_is_taken_while_previous_upload_is_being_processed() {
    let test = Test::new(CaptureKind::TwoD, 3);
    // 3 lights = 6 light uploads (3 off + 3 on) + 1 reference = 7 pictures.
    // With 500ms backend processing per light upload and 100ms settle:
    // - Serial would take 7 * 100ms (settle) + 6 * 500ms (processing) = 3700ms.
    // - Pipelined hides 6 settles (for on0, off1, on1, off2, on2, ref) inside the 6 * 500ms
    //   processing windows, taking only 1 * 100ms (first off) + 6 * 500ms = 3100ms!
    test.world().preview_takes = Duration::ZERO;
    test.world().processing_delay = Duration::from_millis(500);

    let start = tokio::time::Instant::now();
    let (outcome, said) = test.run().await;
    let elapsed = start.elapsed();

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert!(
        elapsed < Duration::from_millis(3300),
        "expected pipelined capture under 3300ms, got {elapsed:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(3100),
        "expected at least 3100ms (first settle + 6 processing windows), got {elapsed:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn late_error_after_early_headers_discards_prefetched_picture_and_recovers() {
    let test = Test::new(CaptureKind::TwoD, 2);
    test.world().processing_delay = Duration::from_millis(200);
    test.world().late_error = Some(422);

    let (outcome, said) = test.run().await;

    assert_eq!(outcome, Ok(()), "{said}");
    test.assert_complete(1);
    assert!(
        test.world().log.contains(&"sync"),
        "expected sync after late error cleared lights_ready: {:?}",
        test.world().log
    );
}

#[tokio::test(start_paused = true)]
async fn a_new_session_gets_its_name_also_if_the_answer_is_lost() {
    for lost in [false, true] {
        let mut test = Test::new(CaptureKind::TwoD, 2);
        test.options.name = Some("Living room".to_owned());
        if lost {
            test.fault("create", 1, Fault::Lost);
        }

        let (outcome, said) = test.run().await;

        assert_eq!(outcome, Ok(()), "{said}");
        assert_eq!(said.contains("SessionRecovered"), lost, "{said}");
        let world = test.world();
        assert_eq!(world.sessions.len(), 1);
        assert_eq!(world.sessions["1"].name.as_deref(), Some("Living room"));
    }
}
