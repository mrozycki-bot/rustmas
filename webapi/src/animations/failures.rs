//! Telling clients about animations which the controller has stopped.

use actix_web::web;
use rustmas_animator::{Controller, PluginFailure};
use tokio::task::JoinHandle;
use webapi_model::state::{StopReason, StoppedAnimation};

use crate::{AnimationController, state::SharedState};

pub(super) fn stopped(animation_id: String, failure: PluginFailure) -> StoppedAnimation {
    StoppedAnimation {
        animation_id,
        reason: match failure {
            PluginFailure::Crashed => StopReason::Crashed,
            PluginFailure::TimedOut => StopReason::TimedOut,
            PluginFailure::OutOfMemory => StopReason::OutOfMemory,
            PluginFailure::InvalidData => StopReason::InvalidData,
        },
    }
}

/// Publishes which animation the controller has stopped, if the lights are off because of that.
pub fn publish_failure(controller: &Controller, state: &SharedState) {
    let failed = controller.stopped_animation().borrow().clone();
    if let Some(failed) = failed {
        state.animation_stopped(stopped(failed.id, failed.failure));
    }
}

/// Publishes when the controller stops an animation, from its creation on. Has to be started after
/// the task which stores what plays, so that the animation isn't started again after a restart.
pub fn publish_failures(
    controller: web::Data<AnimationController>,
    state: SharedState,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut failures = controller.lock().await.stopped_animation();
        while failures.changed().await.is_ok() {
            // Whoever holds the lock may be starting another animation, or publishing that the one
            // which failed right away has been started.
            let controller = controller.lock().await;
            failures.mark_unchanged();
            publish_failure(&controller, &state);
        }
    })
}
