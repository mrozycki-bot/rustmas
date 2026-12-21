//! Settings: event sources, and installing and removing animations.

use std::{collections::HashMap, time::Duration};

use rustmas_webapi_client::{Configuration, ParameterValue, RustmasApiClient};
use web_sys::{DragEvent, FormData, HtmlFormElement, HtmlInputElement, MouseEvent};
use yew::{Callback, Html, Properties, UseReducerHandle, html};
use yew_router::prelude::{Navigator, Routable, use_navigator};

use crate::{
    Route,
    controls::{Debouncer, ParameterControl},
    icons,
    notify::use_notifier,
    state::{Action, AppState},
    window,
};

const SECTIONS: [(&str, &str); 2] = [("events", "Events"), ("animations", "Animations")];

#[derive(Properties, PartialEq)]
pub struct SettingsProps {
    pub section: String,
    pub state: UseReducerHandle<AppState>,
}

/// A link to a route of the app, kept in the page (the scene keeps running).
fn route_link(
    navigator: &Navigator,
    route: Route,
    class: &'static str,
    current: bool,
    children: Html,
) -> Html {
    let onclick = {
        let navigator = navigator.clone();
        let route = route.clone();
        Callback::from(move |e: yew::MouseEvent| {
            if !(e.ctrl_key() || e.meta_key() || e.shift_key()) {
                e.prevent_default();
                navigator.push(&route);
            }
        })
    };
    html! {
        <a href={route.to_path()} {class} aria-current={current.then_some("page")} {onclick}>
            { children }
        </a>
    }
}

#[yew::function_component(Settings)]
pub fn settings(props: &SettingsProps) -> Html {
    let navigator = use_navigator().expect("a router");
    let close = {
        let navigator = navigator.clone();
        Callback::from(move |_: MouseEvent| navigator.push(&Route::Home))
    };
    html! {
        <div class="settings window">
            { window::tab("Settings", Some((close, "Close settings"))) }
            <nav class="snav" aria-label="Settings sections">
                { route_link(&navigator, Route::Home, "btn plain back", false,
                    html! { <>{ icons::chevron_left() }{ "Back" }</> }) }
                <h2 class="sr-only">{ "Settings" }</h2>
                { for SECTIONS.iter().map(|(id, label)| {
                    let on = props.section == *id;
                    route_link(&navigator, Route::Settings { section: id.to_string() },
                        if on { "item sel" } else { "item" }, on, html! { { *label } })
                }) }
            </nav>
            <div class="scroll settings-body">
                if props.section == "animations" {
                    <AnimationsSettings state={props.state.clone()} />
                } else {
                    <EventsSettings />
                }
            </div>
        </div>
    }
}

type EventValues = HashMap<String, HashMap<String, ParameterValue>>;

#[yew::function_component(EventsSettings)]
fn events_settings() -> Html {
    let api = yew::use_context::<RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let generators = yew::use_state(|| None::<Vec<Configuration>>);
    let values = yew::use_state(EventValues::new);
    let debouncer = yew::use_mut_ref(|| Debouncer::new(Duration::from_millis(100)));

    yew::use_effect_with((), {
        let api = api.clone();
        let notify = notify.clone();
        let generators = generators.clone();
        let values = values.clone();
        move |_| {
            wasm_bindgen_futures::spawn_local(async move {
                match api.events_schema().await {
                    Ok(schema) => {
                        values.set(
                            schema
                                .iter()
                                .map(|g| (g.id.clone(), g.values.clone()))
                                .collect(),
                        );
                        generators.set(Some(schema));
                    }
                    Err(e) => notify.failure("Couldn't load the event sources", &e),
                }
            });
        }
    });

    let restart = {
        let api = api.clone();
        let notify = notify.clone();
        Callback::from(move |_| {
            let api = api.clone();
            let notify = notify.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match api.restart_events().await {
                    Ok(()) => notify.info("Event sources restarted"),
                    Err(e) => notify.failure("Couldn't restart the event sources", &e),
                }
            });
        })
    };

    let on_change = |generator: String, parameter: String| {
        let api = api.clone();
        let notify = notify.clone();
        let values = values.clone();
        let debouncer = debouncer.clone();
        Callback::from(move |(value, done): (ParameterValue, bool)| {
            let mut new_values = (*values).clone();
            new_values
                .entry(generator.clone())
                .or_default()
                .insert(parameter.clone(), value);
            values.set(new_values.clone());
            if done || debouncer.borrow_mut().poll() {
                let api = api.clone();
                let notify = notify.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(e) = api.set_events_params(&new_values).await {
                        notify.failure("Couldn't change the event sources", &e);
                    }
                });
            }
        })
    };

    let cards = match &*generators {
        None => html! { <p class="note">{ "Loading the event sources…" }</p> },
        Some(generators) => {
            let shown: Vec<_> = generators
                .iter()
                .filter(|g| !g.schema.parameters.is_empty())
                .collect();
            if shown.is_empty() {
                html! { <p class="note">{ "No event source has settings." }</p> }
            } else {
                html! {
                    <div class="cards">
                        { for shown.into_iter().map(|generator| html! {
                            <div class="card" key={generator.id.clone()}>
                                <h4>{ &generator.name }</h4>
                                { for generator.schema.parameters.iter().map(|schema| html! {
                                    <ParameterControl key={schema.id.clone()} schema={schema.clone()}
                                        value={values.get(&generator.id)
                                            .and_then(|v| v.get(&schema.id)).cloned()}
                                        on_change={on_change(generator.id.clone(), schema.id.clone())} />
                                }) }
                            </div>
                        }) }
                    </div>
                }
            }
        }
    };

    html! {
        <>
            <div class="section-head">
                <div>
                    <h3>{ "Event sources" }</h3>
                    <p>{ "Beats, sound and MIDI that animations can react to." }</p>
                </div>
                <button type="button" class="btn" onclick={restart}>
                    { icons::rotate() }{ "Restart events" }
                </button>
            </div>
            { cards }
        </>
    }
}

#[derive(Properties, PartialEq)]
struct AnimationsSettingsProps {
    state: UseReducerHandle<AppState>,
}

#[yew::function_component(AnimationsSettings)]
fn animations_settings(props: &AnimationsSettingsProps) -> Html {
    let api = yew::use_context::<RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let file = yew::use_state(|| None::<String>);
    let over = yew::use_state(|| false);
    let busy = yew::use_state(|| false);
    let asking = yew::use_state(|| None::<String>);
    let form_ref = yew::use_node_ref();
    let input_ref = yew::use_node_ref();

    let chosen = {
        let file = file.clone();
        let input_ref = input_ref.clone();
        move || {
            let name = input_ref
                .cast::<HtmlInputElement>()
                .and_then(|i| i.files())
                .and_then(|f| f.get(0))
                .map(|f| f.name());
            file.set(name);
        }
    };
    let onchange = {
        let chosen = chosen.clone();
        Callback::from(move |_: yew::Event| chosen())
    };
    let ondragover = {
        let over = over.clone();
        Callback::from(move |e: DragEvent| {
            e.prevent_default();
            over.set(true);
        })
    };
    let ondragleave = {
        let over = over.clone();
        Callback::from(move |_: DragEvent| over.set(false))
    };
    let ondrop = {
        let over = over.clone();
        let input_ref = input_ref.clone();
        Callback::from(move |e: DragEvent| {
            e.prevent_default();
            over.set(false);
            if let (Some(files), Some(input)) = (
                e.data_transfer().and_then(|d| d.files()),
                input_ref.cast::<HtmlInputElement>(),
            ) && files.length() > 0
            {
                input.set_files(Some(&files));
                chosen();
            }
        })
    };

    let install = {
        let api = api.clone();
        let notify = notify.clone();
        let state = props.state.clone();
        let file = file.clone();
        let busy = busy.clone();
        let form_ref = form_ref.clone();
        Callback::from(move |e: yew::SubmitEvent| {
            e.prevent_default();
            let Some(form) = form_ref
                .cast::<HtmlFormElement>()
                .and_then(|f| FormData::new_with_form(&f).ok().map(|d| (f, d)))
            else {
                return;
            };
            let name = (*file).clone().unwrap_or_default();
            busy.set(true);
            let (api, notify, state, file, busy) = (
                api.clone(),
                notify.clone(),
                state.clone(),
                file.clone(),
                busy.clone(),
            );
            wasm_bindgen_futures::spawn_local(async move {
                match api.install_animation(form.1).await {
                    Ok(animations) => {
                        state.dispatch(Action::AnimationsChanged(animations));
                        notify.info(format!("Installed {name}"));
                        form.0.reset();
                        file.set(None);
                    }
                    Err(e) => notify.failure(&format!("Couldn't install {name}"), &e),
                }
                busy.set(false);
            });
        })
    };

    let refresh = {
        let api = api.clone();
        let notify = notify.clone();
        let state = props.state.clone();
        Callback::from(move |_| {
            let (api, notify, state) = (api.clone(), notify.clone(), state.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match api.discover_animations().await {
                    Ok(animations) => {
                        notify.info(format!("Found {} animations", animations.len()));
                        state.dispatch(Action::AnimationsChanged(animations));
                    }
                    Err(e) => notify.failure("Couldn't refresh the list", &e),
                }
            });
        })
    };

    let remove = |id: String, name: String| {
        let api = api.clone();
        let notify = notify.clone();
        let state = props.state.clone();
        let asking = asking.clone();
        Callback::from(move |_| {
            let (api, notify, state, asking) =
                (api.clone(), notify.clone(), state.clone(), asking.clone());
            let (id, name) = (id.clone(), name.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match api.remove_animation(id).await {
                    Ok(animations) => {
                        state.dispatch(Action::AnimationsChanged(animations));
                        notify.info(format!("Removed {name}"));
                    }
                    Err(e) => notify.failure(&format!("Couldn't remove {name}"), &e),
                }
                asking.set(None);
            });
        })
    };

    let animations = props.state.animations.as_deref();
    let label = (*file)
        .clone()
        .unwrap_or_else(|| "Choose a .crab file".to_owned());

    html! {
        <>
            <div class="section-head">
                <div>
                    <h3>{ "Install an animation" }</h3>
                    <p>{ "A plugin is a .crab file." }</p>
                </div>
            </div>
            <form ref={form_ref} onsubmit={install} style="display: contents">
                <label class={if *over { "dropzone over" } else { "dropzone" }}
                    {ondragover} {ondragleave} {ondrop}>
                    { icons::upload() }
                    <span class="text">
                        <b>{ label }</b><br />
                        <span class="hint">{ "Drop a file here or choose one" }</span>
                    </span>
                    <input ref={input_ref} type="file" name="file" accept=".crab" {onchange} />
                </label>
                <div class="right">
                    <button type="submit" class="btn gold" disabled={file.is_none() || *busy}>
                        { if *busy { "Installing…" } else { "Install animation" } }
                    </button>
                </div>
            </form>
            <div class="section-head">
                <div>
                    <h3>{ "Installed animations" }</h3>
                    <p>{
                        match animations {
                            Some(a) => format!("{} registered.", a.len()),
                            None => "Loading…".to_owned(),
                        }
                    }</p>
                </div>
                <button type="button" class="btn" onclick={refresh}>
                    { icons::rotate() }{ "Refresh list" }
                </button>
            </div>
            <ul class="installed">
                { for animations.unwrap_or_default().iter().map(|animation| {
                    let is_asking = asking.as_deref() == Some(animation.id.as_str());
                    let ask = {
                        let asking = asking.clone();
                        let id = animation.id.clone();
                        Callback::from(move |_| asking.set(Some(id.clone())))
                    };
                    let keep = {
                        let asking = asking.clone();
                        Callback::from(move |_| asking.set(None))
                    };
                    html! {
                        <li key={animation.id.clone()}>
                            <span class="name">{ &animation.name }</span>
                            if is_asking {
                                <button type="button" class="btn danger"
                                    onclick={remove(animation.id.clone(), animation.name.clone())}>
                                    { "Remove" }
                                </button>
                                <button type="button" class="btn plain" onclick={keep}>{ "Keep" }</button>
                            } else {
                                <button type="button" class="btn ico plain"
                                    aria-label={format!("Remove {}", animation.name)} title="Remove"
                                    onclick={ask}>{ icons::trash() }</button>
                            }
                        </li>
                    }
                }) }
            </ul>
        </>
    }
}
