use std::{collections::HashMap, sync::Arc};

use log::warn;
use rustmas_animator::Controller;
use tokio::sync::watch;
use webapi_model::{
    Animation, Configuration, ParameterValue,
    state::{Playing, PlayingValues, PointsInUse, StateUpdate, StoppedAnimation},
};

type Values = HashMap<String, ParameterValue>;

/// The current state, with the revision each part last changed in.
#[derive(Default)]
pub struct State {
    revision: u64,
    /// The animation playing or its schema.
    playing_revision: u64,
    animation: Option<Configuration>,
    /// Why the lights are off, if an animation has been stopped.
    stopped: Option<StoppedAnimation>,
    /// What the values are compared with to tell whether they are saved.
    saved: Values,
    /// The values, or whether they are saved.
    values_revision: u64,
    animations_revision: u64,
    animations: Vec<Animation>,
    event_generators_revision: u64,
    event_generators: Vec<Configuration>,
    points_revision: u64,
    points: PointsInUse,
    captures_revision: u64,
}

impl State {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn unsaved(&self) -> bool {
        self.animation
            .as_ref()
            .is_some_and(|a| a.values != self.saved)
    }

    /// What changed after the revision `seen`; everything if there is none.
    pub fn since(&self, seen: Option<u64>) -> StateUpdate {
        let changed = |revision: u64| seen.is_none_or(|seen| revision > seen);
        let playing = changed(self.playing_revision).then(|| Playing {
            animation: self.animation.clone(),
            unsaved: self.unsaved(),
            stopped: self.stopped.clone(),
        });
        let values = self
            .animation
            .as_ref()
            .filter(|_| playing.is_none() && changed(self.values_revision))
            .map(|animation| PlayingValues {
                animation_id: animation.id.clone(),
                values: animation.values.clone(),
                unsaved: self.unsaved(),
            });
        StateUpdate {
            revision: self.revision,
            playing,
            values,
            animations: changed(self.animations_revision).then(|| self.animations.clone()),
            event_generators: changed(self.event_generators_revision)
                .then(|| self.event_generators.clone()),
            points: changed(self.points_revision).then(|| self.points.clone()),
            captures: changed(self.captures_revision).then_some(self.captures_revision),
        }
    }
}

/// Publishes changes of the state. Clones share it.
///
/// Whoever makes a change publishes it before unlocking the controller, so that changes are
/// published in the order they were made in.
#[derive(Clone, Default)]
pub struct SharedState(Arc<watch::Sender<State>>);

impl SharedState {
    pub fn subscribe(&self) -> watch::Receiver<State> {
        self.0.subscribe()
    }

    fn change(&self, change: impl FnOnce(&mut State, u64)) -> u64 {
        let mut revision = 0;
        self.0.send_modify(|state| {
            state.revision += 1;
            revision = state.revision;
            change(state, revision);
        });
        revision
    }

    /// Another animation plays, or the same one was started anew. The values it has now count as
    /// saved, unless `saved` says which ones are.
    pub async fn animation_started(&self, controller: &Controller, saved: Option<Values>) {
        let animation = current_animation(controller).await;
        self.change(|state, revision| {
            state.saved = saved
                .or_else(|| animation.as_ref().map(|a| a.values.clone()))
                .unwrap_or_default();
            state.animation = animation;
            state.stopped = None;
            state.playing_revision = revision;
        });
    }

    /// The controller has stopped an animation, or it could not continue after a restart, so the
    /// lights are off.
    pub fn animation_stopped(&self, stopped: StoppedAnimation) {
        self.change(|state, revision| {
            state.animation = None;
            state.saved = Values::new();
            state.stopped = Some(stopped);
            state.playing_revision = revision;
        });
    }

    /// The animation was created anew with the values it had, or turned off.
    pub async fn animation_recreated(&self, controller: &Controller) {
        let animation = current_animation(controller).await;
        self.change(|state, revision| {
            state.animation = animation;
            state.stopped = None;
            state.playing_revision = revision;
        });
    }

    /// The animation playing has the configuration given now. Returns the revision.
    pub fn values_changed(&self, configuration: Configuration) -> u64 {
        self.change(|state, revision| {
            let same_schema = state
                .animation
                .as_ref()
                .is_some_and(|a| a.id == configuration.id && a.schema == configuration.schema);
            state.animation = Some(configuration);
            if same_schema {
                state.values_revision = revision;
            } else {
                state.playing_revision = revision;
            }
        })
    }

    /// The values the animation has now were saved, or restored from the saved ones.
    pub fn values_saved(&self) {
        self.change(|state, revision| {
            state.saved = state
                .animation
                .as_ref()
                .map(|a| a.values.clone())
                .unwrap_or_default();
            state.values_revision = revision;
        });
    }

    pub fn animations_changed(&self, animations: Vec<Animation>) {
        self.change(|state, revision| {
            state.animations = animations;
            state.animations_revision = revision;
        });
    }

    /// Other points are in use, which the list of captures shows too.
    pub fn points_changed(&self, points: PointsInUse) {
        self.change(|state, revision| {
            state.points = points;
            state.points_revision = revision;
            state.captures_revision = revision;
        });
    }

    /// The list of captures has changed, or what it says about one. Not for every picture of a
    /// capture going on.
    pub fn captures_changed(&self) {
        self.change(|state, revision| state.captures_revision = revision);
    }

    /// Reads the parameters of the event generators again. Returns the revision.
    pub async fn event_generators_changed(&self, controller: &Controller) -> u64 {
        let mut event_generators = controller.get_event_generator_parameters().await;
        event_generators.sort_by(|a, b| a.id.cmp(&b.id));
        self.change(|state, revision| {
            state.event_generators = event_generators;
            state.event_generators_revision = revision;
        })
    }
}

async fn current_animation(controller: &Controller) -> Option<Configuration> {
    controller.current_animation_id().await?;
    controller
        .get_parameters()
        .await
        .inspect_err(|e| warn!("Cannot read the parameters of the animation: {e}"))
        .ok()
}
