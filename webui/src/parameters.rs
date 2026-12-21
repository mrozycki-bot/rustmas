//! The parameters panel: one control per parameter, the custom triggers, save, reset and reload,
//! and the question asked when switching away from unsaved changes.

use std::time::Duration;

use rustmas_webapi_client::ParameterValue;
use yew::{Callback, Html, Properties, UseReducerHandle, html};

use crate::{
    controls::{Debouncer, ParameterControl},
    i18n::{Translator, use_t},
    state::{Action, AppState, Ops},
    window,
};

#[derive(Properties, PartialEq)]
pub struct ParametersPanelProps {
    pub state: UseReducerHandle<AppState>,
    pub ops: Ops,
    /// Extra classes (`shown` on the phone's tab).
    pub class: &'static str,
}

/// The question before switching, with the animation picked in bold.
fn switch_prompt(t: &Translator, next: &str, current: &str) -> Html {
    // Stands for the animation picked, to find where the message puts it.
    const MARK: &str = "\u{E000}";
    let text = t.t_args(
        "switch-prompt",
        &[("next", MARK.into()), ("current", current.into())],
    );
    match text.split_once(MARK) {
        Some((before, after)) => html! {
            <>{ before.to_owned() }<b>{ next.to_owned() }</b>{ after.to_owned() }</>
        },
        None => html! { { text } },
    }
}

#[yew::function_component(ParametersPanel)]
pub fn parameters_panel(props: &ParametersPanelProps) -> Html {
    let state = &props.state;
    let debouncer = yew::use_mut_ref(|| Debouncer::new(Duration::from_millis(100)));
    let t = use_t();

    let name = state.current_name();
    let config = state
        .config
        .as_ref()
        .filter(|c| state.current.as_deref() == Some(c.id.as_str()))
        .map(|c| state.texts.configuration(&t, c));
    let config = config.as_ref();

    let on_change = |id: String| {
        let state = state.clone();
        let ops = props.ops.clone();
        let debouncer = debouncer.clone();
        Callback::from(move |(value, done): (ParameterValue, bool)| {
            let mut values = state.values.clone();
            values.insert(id.clone(), value.clone());
            state.dispatch(Action::SetValue(id.clone(), value));
            if done || debouncer.borrow_mut().poll() {
                ops.send_values(values);
            }
        })
    };

    let prompt = state.pending_switch.as_ref().map(|pending| {
        let pending_name = state.name(pending);
        let switch = {
            let ops = props.ops.clone();
            let (id, name) = (pending.clone(), pending_name.clone());
            Callback::from(move |_| ops.switch(id.clone(), name.clone()))
        };
        let save_then_switch = {
            let ops = props.ops.clone();
            let (id, name) = (pending.clone(), pending_name.clone());
            Callback::from(move |_| ops.save_then_switch(id.clone(), name.clone()))
        };
        let keep = {
            let state = state.clone();
            Callback::from(move |_| state.dispatch(Action::CancelSwitch))
        };
        html! {
            <div class="prompt" role="alert">
                <span>
                    { switch_prompt(&t, &pending_name, &name.clone().unwrap_or_default()) }
                </span>
                <div class="actions">
                    <button type="button" class="btn gold" onclick={switch}>
                        { t.t("switch-confirm") }
                    </button>
                    <button type="button" class="btn" onclick={save_then_switch}>
                        { t.t("switch-save-first") }
                    </button>
                    <button type="button" class="btn plain" onclick={keep}>
                        { t.t("switch-keep") }
                    </button>
                </div>
            </div>
        }
    });

    let body = match (&state.current, config) {
        (None, _) => html! {
            <p class="note">{ t.t("params-lights-off") }</p>
        },
        (Some(_), None) => html! { <p class="note">{ t.t("loading") }</p> },
        (Some(_), Some(config)) => {
            let triggers = &config.schema.custom_triggers;
            html! {
                <>
                    if config.schema.parameters.is_empty() {
                        <p class="note">{ t.t("params-none") }</p>
                    }
                    { for config.schema.parameters.iter().map(|schema| html! {
                        <ParameterControl key={schema.id.clone()} schema={schema.clone()}
                            value={state.values.get(&schema.id).cloned()}
                            on_change={on_change(schema.id.clone())} />
                    }) }
                    if !triggers.is_empty() {
                        <div class="control">
                            <span class="control-name">{ t.t("params-actions") }</span>
                            <div class="triggers">
                                { for triggers.iter().map(|trigger| {
                                    let onclick = {
                                        let ops = props.ops.clone();
                                        let id = trigger.value.clone();
                                        let name = trigger.name.clone();
                                        Callback::from(move |_| ops.trigger(id.clone(), name.clone()))
                                    };
                                    html! {
                                        <button type="button" class="btn"
                                            title={trigger.description.clone()} {onclick}>
                                            { &trigger.name }
                                        </button>
                                    }
                                }) }
                            </div>
                        </div>
                    }
                </>
            }
        }
    };

    let has_params = config.is_some_and(|c| !c.schema.parameters.is_empty());
    let footer = has_params.then(|| {
        let reload = {
            let ops = props.ops.clone();
            Callback::from(move |_| ops.reload())
        };
        let reset = {
            let ops = props.ops.clone();
            Callback::from(move |_| ops.reset())
        };
        let save = {
            let ops = props.ops.clone();
            Callback::from(move |_| ops.save())
        };
        html! {
            <div class="params-foot">
                <button type="button" class="btn" title={t.t("params-reload-hint")}
                    onclick={reload}>{ t.t("params-reload") }</button>
                <button type="button" class="btn" title={t.t("params-reset-hint")}
                    onclick={reset}>{ t.t("params-reset") }</button>
                <button type="button" class="btn gold" onclick={save}>{ t.t("params-save") }</button>
            </div>
        }
    });

    html! {
        <section class={format!("panel params window {}", props.class)}
            aria-label={t.t("params-panel")}>
            { window::panel_tab(&t.t("tab-parameters")) }
            <div class="params-head">
                <div>
                    <h2 class="display-heading">{ name.unwrap_or_else(|| t.t("lights-off")) }</h2>
                </div>
                if state.dirty {
                    <span class="pill">{ t.t("params-unsaved") }</span>
                }
            </div>
            { for prompt }
            <div class="scroll params-body">{ body }</div>
            { for footer }
        </section>
    }
}
