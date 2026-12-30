//! What the home screen knows about the animations, and the requests that change it.
//!
//! The backend sends the state shared by all clients, also after the requests made here, so what
//! the requests answer only counts while its websocket isn't connected.

use std::{collections::HashMap, rc::Rc};

use animation_api::event::Event;
use gloo_timers::future::TimeoutFuture;
use rustmas_webapi_client::{
    Animation, Configuration, ParameterValue, RustmasApiClient,
    state::{PlayingPlaylist, PointsInUse, StateUpdate, StopReason, StoppedAnimation},
};
use yew::{Reducible, UseReducerDispatcher};

use crate::{
    edits::{Batch, EditQueue, Key, Sent, SharedValues},
    i18n::{AnimationTexts, Translator},
    live::{Live, LiveEvent},
    notify::Notifier,
};

/// Changes of a control being dragged are sent at most this often.
const SEND_INTERVAL_MS: u32 = 100;

/// A control not used for this long shows the shared value, even if it didn't tell that the user
/// let go of it.
const EDIT_EXPIRES_MS: u32 = 5000;

#[derive(Clone, Default, PartialEq)]
pub struct AppState {
    /// Sorted by name; `None` until loaded.
    pub animations: Option<Vec<Animation>>,
    /// The animation playing; `None` with the lights off.
    pub current: Option<String>,
    /// Schema of the animation playing. Its values are in `params`.
    pub config: Option<Configuration>,
    /// The values of the animation playing, possibly changed since the last save.
    pub params: SharedValues,
    /// The shared values differ from the saved ones.
    unsaved: bool,
    /// The playlist playing. Known only while the shared state is being received.
    pub playlist: Option<PlayingPlaylist>,
    /// Why the lights are off, if the backend has stopped an animation.
    pub stopped: Option<StoppedAnimation>,
    /// The event sources, `None` until loaded. Their values are in `events`.
    pub generators: Option<Vec<Configuration>>,
    pub events: SharedValues,
    /// Which positions of the lights are in use; `None` until known.
    pub points: Option<PointsInUse>,
    /// Grows whenever a capture changes; `None` until known.
    pub captures: Option<u64>,
    /// The shared state is being received.
    pub live: bool,
    /// An animation picked while there were unsaved changes, waiting for an answer.
    pub pending_switch: Option<String>,
    /// The translations of the animations into the language of the page.
    pub texts: AnimationTexts,
}

impl AppState {
    /// The values differ from the saved ones, whoever changed them.
    pub fn dirty(&self) -> bool {
        self.unsaved || self.params.edited()
    }

    /// The value shown for a parameter of the animation playing.
    pub fn param(&self, id: &str) -> Option<&ParameterValue> {
        self.params.get(self.current.as_deref()?, id)
    }

    /// Another animation plays, or the same one with a new configuration.
    fn play(&mut self, config: Option<Configuration>, unsaved: bool) {
        let id = config.as_ref().map(|c| c.id.clone());
        if id != self.current {
            // The question whether to switch away from the previous one is settled.
            self.pending_switch = None;
        }
        self.params.replace(
            config
                .iter()
                .map(|c| (c.id.clone(), c.values.clone()))
                .collect(),
        );
        self.current = id;
        self.config = config;
        self.unsaved = unsaved;
        self.stopped = None;
    }

    fn set_generators(&mut self, generators: Vec<Configuration>) {
        self.events.replace(
            generators
                .iter()
                .map(|g| (g.id.clone(), g.values.clone()))
                .collect(),
        );
        self.generators = Some(generators);
    }

    /// The entry of a playlist which plays.
    pub fn entry(&self) -> Option<u64> {
        self.playlist.as_ref().map(|p| p.entry_id)
    }

    fn update(&mut self, update: StateUpdate) {
        if let Some(program) = update.program {
            let entry = self.entry();
            self.playlist = program.playlist;
            if self.entry() != entry {
                // They were made to the previous entry, maybe one of the same animation.
                self.params.forget_edits();
            }
        }
        if let Some(playing) = update.playing {
            self.play(playing.animation, playing.unsaved);
            self.stopped = playing.stopped;
        }
        if let Some(values) = update.values {
            self.params
                .replace(HashMap::from([(values.animation_id, values.values)]));
            self.unsaved = values.unsaved;
        }
        if let Some(animations) = update.animations {
            self.animations = Some(sorted(animations));
        }
        if let Some(generators) = update.event_generators {
            self.set_generators(generators);
        }
        if let Some(points) = update.points {
            self.points = Some(points);
        }
        if let Some(captures) = update.captures {
            self.captures = Some(captures);
        }
        self.params.advance(update.revision);
        self.events.advance(update.revision);
        if !self.dirty() {
            // Someone saved or undid the changes that the question about switching is about.
            self.pending_switch = None;
        }
    }

    fn values_mut(&mut self, target: Target) -> &mut SharedValues {
        match target {
            Target::Params => &mut self.params,
            Target::Events => &mut self.events,
        }
    }

    pub fn animation(&self, id: &str) -> Option<&Animation> {
        self.animations.as_ref()?.iter().find(|a| a.id == id)
    }

    pub fn current_animation(&self) -> Option<&Animation> {
        self.current.as_deref().and_then(|id| self.animation(id))
    }

    /// The animations with their names translated, sorted by them; `None` until loaded.
    pub fn translated_animations(&self) -> Option<Vec<Animation>> {
        let mut animations: Vec<Animation> = self
            .animations
            .as_ref()?
            .iter()
            .map(|a| self.texts.animation(a))
            .collect();
        animations.sort_by_key(|a| a.name.to_lowercase());
        Some(animations)
    }

    /// The translated name of the animation `id`.
    pub fn name(&self, id: &str) -> String {
        let name = self
            .animation(id)
            .map(|a| a.name.as_str())
            .or_else(|| {
                self.config
                    .as_ref()
                    .filter(|c| c.id == id)
                    .map(|c| c.name.as_str())
            })
            .unwrap_or(id);
        self.texts.name(id, name)
    }

    /// Tells which animation the backend has stopped and why, if it has.
    pub fn stopped_text(&self, t: &Translator) -> Option<String> {
        let stopped = self.stopped.as_ref()?;
        let message = match stopped.reason {
            StopReason::Crashed => "stopped-crashed",
            StopReason::TimedOut => "stopped-timed-out",
            StopReason::OutOfMemory => "stopped-out-of-memory",
            StopReason::InvalidData => "stopped-invalid-data",
        };
        let name = self.name(&stopped.animation_id);
        Some(t.t_args(message, &[("name", name.into())]))
    }

    /// The translated name of the animation playing, if any.
    pub fn current_name(&self) -> Option<String> {
        self.current.as_deref().map(|id| self.name(id))
    }
}

/// What a changed parameter belongs to.
#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    Params,
    Events,
}

pub enum Action {
    /// News about the shared state.
    Live(LiveEvent),
    Listed {
        animations: Vec<Animation>,
        current: Option<String>,
    },
    AnimationsChanged(Vec<Animation>),
    /// Another animation plays (or none): its configuration as the backend sent it.
    Switched(Option<Configuration>),
    /// The values were reset or the animation reloaded.
    Reloaded(Configuration),
    EventSources(Vec<Configuration>),
    /// The user changed a parameter.
    Changed {
        target: Target,
        key: Key,
        value: ParameterValue,
        number: u64,
        done: bool,
    },
    /// The backend made changes: they are in this revision of the shared state.
    Confirmed {
        target: Target,
        sent: Sent,
        revision: u64,
    },
    Refused {
        target: Target,
        sent: Sent,
    },
    /// The changes were made a while ago.
    Expired {
        target: Target,
        sent: Sent,
    },
    Saved,
    AskSwitch(String),
    CancelSwitch,
    Translated(AnimationTexts),
}

fn sorted(mut animations: Vec<Animation>) -> Vec<Animation> {
    animations.sort_by_key(|a| a.name.to_lowercase());
    animations
}

impl Reducible for AppState {
    type Action = Action;

    fn reduce(self: Rc<Self>, action: Action) -> Rc<Self> {
        let mut state = Rc::unwrap_or_clone(self);
        match action {
            Action::Live(LiveEvent::Update { update, first }) => {
                if first {
                    state.live = true;
                }
                state.update(*update);
            }
            Action::Live(LiveEvent::Disconnected) => {
                state.live = false;
                state.playlist = None;
                state.params.disconnect();
                state.events.disconnect();
            }
            // The shared state is newer than what these requests answered.
            Action::Listed { .. }
            | Action::AnimationsChanged(_)
            | Action::Reloaded(_)
            | Action::Saved
            | Action::EventSources(_)
                if state.live => {}
            Action::Switched(_) if state.live => state.pending_switch = None,
            Action::Listed {
                animations,
                current,
            } => {
                state.animations = Some(sorted(animations));
                state.current = current;
            }
            Action::AnimationsChanged(animations) => state.animations = Some(sorted(animations)),
            Action::Switched(config) => {
                state.play(config, false);
                state.pending_switch = None;
            }
            Action::Reloaded(config) => state.play(Some(config), false),
            Action::Saved => state.unsaved = false,
            Action::EventSources(generators) => state.set_generators(generators),
            Action::Changed {
                target,
                key,
                value,
                number,
                done,
            } => {
                if target == Target::Params && !state.live {
                    state.unsaved = true;
                }
                state.values_mut(target).change(key, value, number, done);
            }
            Action::Confirmed {
                target,
                sent,
                revision,
            } => {
                let revision = state.live.then_some(revision);
                state.values_mut(target).confirm(&sent, revision);
            }
            Action::Refused { target, sent } => state.values_mut(target).fail(&sent),
            Action::Expired { target, sent } => state.values_mut(target).expire(&sent),
            Action::AskSwitch(id) => state.pending_switch = Some(id),
            Action::CancelSwitch => state.pending_switch = None,
            Action::Translated(texts) => state.texts = texts,
        }
        Rc::new(state)
    }
}

/// The requests of the home screen. Each reports its outcome with a toast.
#[derive(Clone, PartialEq)]
pub struct Ops {
    pub param_edits: EditQueue,
    pub event_edits: EditQueue,
    pub api: RustmasApiClient,
    pub dispatch: UseReducerDispatcher<AppState>,
    pub notify: Notifier,
    pub t: Translator,
}

impl Ops {
    fn spawn(&self, f: impl AsyncFnOnce(Self) + 'static) {
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move { f(this).await });
    }

    pub fn load(&self) {
        self.spawn(async |ops| {
            match ops.api.list_animations().await {
                Ok(list) => {
                    let lights_off = list.current_animation_id.is_none();
                    ops.dispatch.dispatch(Action::Listed {
                        animations: list.animations,
                        current: list.current_animation_id,
                    });
                    if lights_off {
                        return;
                    }
                }
                Err(e) => {
                    return ops.notify.failure(&ops.t.t("error-load-animations"), &e);
                }
            }
            match ops.api.get_params().await {
                Ok(config) => ops.dispatch.dispatch(Action::Switched(config)),
                Err(e) => ops.notify.failure(&ops.t.t("error-load-parameters"), &e),
            }
        });
    }

    pub fn switch(&self, id: String, name: String) {
        self.spawn(async move |ops| match ops.api.switch_animation(id).await {
            Ok(config) => ops.dispatch.dispatch(Action::Switched(Some(config))),
            Err(e) => {
                ops.dispatch.dispatch(Action::CancelSwitch);
                ops.notify
                    .failure(&ops.t.t_args("error-switch", &[("name", name.into())]), &e)
            }
        });
    }

    /// Saves the parameters of `current`, then switches to the animation `id`.
    pub fn save_then_switch(&self, current: String, id: String, name: String) {
        self.spawn(async move |ops| {
            ops.param_edits.flushed().await;
            if let Err(e) = ops.api.save_params(current).await {
                ops.dispatch.dispatch(Action::CancelSwitch);
                return ops.notify.failure(&ops.t.t("error-save"), &e);
            }
            ops.dispatch.dispatch(Action::Saved);
            ops.switch(id, name);
        });
    }

    pub fn turn_off(&self) {
        self.spawn(async |ops| match ops.api.turn_off().await {
            Ok(()) => {
                ops.dispatch.dispatch(Action::Switched(None));
                ops.notify.info(ops.t.t("done-turn-off"));
            }
            Err(e) => ops.notify.failure(&ops.t.t("error-turn-off"), &e),
        });
    }

    /// Changes a parameter of the animation playing. `done` when the user let go of the control.
    pub fn change_param(
        &self,
        animation: String,
        entry: Option<u64>,
        id: String,
        value: ParameterValue,
        done: bool,
    ) {
        self.change(Target::Params, (animation, id), entry, value, done);
    }

    /// Changes a parameter of an event source.
    pub fn change_event_param(
        &self,
        generator: String,
        id: String,
        value: ParameterValue,
        done: bool,
    ) {
        self.change(Target::Events, (generator, id), None, value, done);
    }

    fn change(
        &self,
        target: Target,
        key: Key,
        entry: Option<u64>,
        value: ParameterValue,
        done: bool,
    ) {
        let queue = match target {
            Target::Params => &self.param_edits,
            Target::Events => &self.event_edits,
        }
        .clone();
        let number = queue.push(key.clone(), value.clone(), entry);
        self.dispatch.dispatch(Action::Changed {
            target,
            key,
            value,
            number,
            done,
        });
        if queue.start() {
            self.spawn(async move |ops| {
                while let Some(batch) = queue.take() {
                    let pause = TimeoutFuture::new(SEND_INTERVAL_MS);
                    ops.send(target, batch).await;
                    pause.await;
                }
            });
        }
    }

    async fn send(&self, target: Target, batch: Batch) {
        let Batch {
            owner,
            entry,
            values,
            sent,
        } = batch;
        let result = match target {
            Target::Params => self.api.set_params(owner, entry, values).await,
            Target::Events => {
                self.api
                    .set_events_params(HashMap::from([(owner, values)]))
                    .await
            }
        };
        match result {
            Ok(revision) => {
                self.dispatch.dispatch(Action::Confirmed {
                    target,
                    sent: sent.clone(),
                    revision,
                });
                self.spawn(async move |ops| {
                    TimeoutFuture::new(EDIT_EXPIRES_MS).await;
                    ops.dispatch.dispatch(Action::Expired { target, sent });
                });
            }
            Err(e) => {
                self.dispatch.dispatch(Action::Refused { target, sent });
                // Another animation or entry started while the control was used.
                if !e.is_not_playing() {
                    let message = match target {
                        Target::Params => "error-change-parameters",
                        Target::Events => "error-events-change",
                    };
                    self.notify.failure(&self.t.t(message), &e);
                }
            }
        }
    }

    pub fn save(&self, animation: String) {
        self.spawn(async move |ops| {
            ops.param_edits.flushed().await;
            match ops.api.save_params(animation).await {
                Ok(()) => {
                    ops.dispatch.dispatch(Action::Saved);
                    ops.notify.info(ops.t.t("done-save"));
                }
                Err(e) => ops.notify.failure(&ops.t.t("error-save"), &e),
            }
        });
    }

    pub fn reset(&self, animation: String, entry: Option<u64>) {
        self.spawn(async move |ops| {
            ops.param_edits.flushed().await;
            match ops.api.reset_params(animation, entry).await {
                Ok(config) => {
                    ops.dispatch.dispatch(Action::Reloaded(config));
                    ops.notify.info(ops.t.t("done-reset"));
                }
                Err(e) => ops.notify.failure(&ops.t.t("error-reset"), &e),
            }
        });
    }

    /// Follows the shared state until the result is dropped.
    pub fn follow(&self) -> Live {
        let dispatch = self.dispatch.clone();
        Live::follow(self.api.state().to_string(), move |event| {
            dispatch.dispatch(Action::Live(event))
        })
    }

    /// Loads the event sources, unless they come with the shared state.
    pub fn load_event_sources(&self) {
        self.spawn(async |ops| match ops.api.events_schema().await {
            Ok(generators) => ops.dispatch.dispatch(Action::EventSources(generators)),
            Err(e) => ops.notify.failure(&ops.t.t("error-events-load"), &e),
        });
    }

    pub fn reload(&self) {
        self.spawn(async |ops| match ops.api.reload_animation().await {
            Ok(config) => {
                ops.dispatch.dispatch(Action::Reloaded(config));
                ops.notify.info(ops.t.t("done-reload"));
            }
            Err(e) => ops.notify.failure(&ops.t.t("error-reload"), &e),
        });
    }

    pub fn trigger(&self, trigger_id: String, name: String) {
        self.spawn(async move |ops| {
            match ops
                .api
                .send_event(Event::CustomTrigger { trigger_id })
                .await
            {
                Ok(()) => ops
                    .notify
                    .info(ops.t.t_args("done-trigger", &[("name", name.into())])),
                Err(e) => ops
                    .notify
                    .failure(&ops.t.t_args("error-trigger", &[("name", name.into())]), &e),
            }
        });
    }
}
