//! What the home screen knows about the animations, and the requests that change it.

use std::{collections::HashMap, rc::Rc};

use animation_api::event::Event;
use rustmas_webapi_client::{Animation, Configuration, ParameterValue, RustmasApiClient};
use yew::{Reducible, UseReducerDispatcher};

use crate::{
    i18n::{AnimationTexts, Translator},
    notify::Notifier,
};

#[derive(Clone, Default, PartialEq)]
pub struct AppState {
    /// Sorted by name; `None` until loaded.
    pub animations: Option<Vec<Animation>>,
    /// The animation playing; `None` with the lights off.
    pub current: Option<String>,
    /// Schema and values of the animation playing.
    pub config: Option<Configuration>,
    /// The values shown, possibly changed since the last save.
    pub values: HashMap<String, ParameterValue>,
    /// The values differ from the saved ones.
    pub dirty: bool,
    /// An animation picked while there were unsaved changes, waiting for an answer.
    pub pending_switch: Option<String>,
    /// The translations of the animations into the language of the page.
    pub texts: AnimationTexts,
}

impl AppState {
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

    /// The translated name of the animation playing, if any.
    pub fn current_name(&self) -> Option<String> {
        self.current.as_deref().map(|id| self.name(id))
    }
}

pub enum Action {
    Listed {
        animations: Vec<Animation>,
        current: Option<String>,
    },
    AnimationsChanged(Vec<Animation>),
    /// Another animation plays (or none): its configuration as the backend sent it.
    Switched(Option<Configuration>),
    /// The values were reset or the animation reloaded.
    Reloaded(Configuration),
    SetValue(String, ParameterValue),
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
        let state = Rc::unwrap_or_clone(self);
        Rc::new(match action {
            Action::Listed {
                animations,
                current,
            } => AppState {
                animations: Some(sorted(animations)),
                current,
                ..state
            },
            Action::AnimationsChanged(animations) => AppState {
                animations: Some(sorted(animations)),
                ..state
            },
            Action::Switched(config) => AppState {
                current: config.as_ref().map(|c| c.id.clone()),
                values: config
                    .as_ref()
                    .map(|c| c.values.clone())
                    .unwrap_or_default(),
                config,
                dirty: false,
                pending_switch: None,
                ..state
            },
            Action::Reloaded(config) => AppState {
                current: Some(config.id.clone()),
                values: config.values.clone(),
                config: Some(config),
                dirty: false,
                ..state
            },
            Action::SetValue(id, value) => {
                let mut values = state.values.clone();
                values.insert(id, value);
                AppState {
                    values,
                    dirty: true,
                    ..state
                }
            }
            Action::Saved => AppState {
                dirty: false,
                ..state
            },
            Action::AskSwitch(id) => AppState {
                pending_switch: Some(id),
                ..state
            },
            Action::CancelSwitch => AppState {
                pending_switch: None,
                ..state
            },
            Action::Translated(texts) => AppState { texts, ..state },
        })
    }
}

/// The requests of the home screen. Each reports its outcome with a toast.
#[derive(Clone, PartialEq)]
pub struct Ops {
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

    pub fn save_then_switch(&self, id: String, name: String) {
        self.spawn(async move |ops| {
            if let Err(e) = ops.api.save_params().await {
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

    /// Sends the full set of values (the plugin ignores a partial one).
    pub fn send_values(&self, values: HashMap<String, ParameterValue>) {
        self.spawn(async move |ops| {
            if let Err(e) = ops.api.set_params(&values).await {
                ops.notify.failure(&ops.t.t("error-change-parameters"), &e);
            }
        });
    }

    pub fn save(&self) {
        self.spawn(async |ops| match ops.api.save_params().await {
            Ok(()) => {
                ops.dispatch.dispatch(Action::Saved);
                ops.notify.info(ops.t.t("done-save"));
            }
            Err(e) => ops.notify.failure(&ops.t.t("error-save"), &e),
        });
    }

    pub fn reset(&self) {
        self.spawn(async |ops| match ops.api.reset_params().await {
            Ok(config) => {
                ops.dispatch.dispatch(Action::Reloaded(config));
                ops.notify.info(ops.t.t("done-reset"));
            }
            Err(e) => ops.notify.failure(&ops.t.t("error-reset"), &e),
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
