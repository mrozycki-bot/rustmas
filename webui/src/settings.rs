//! Settings: the schedule (in [`schedule`](crate::schedule)), event sources, installing and removing animations, captures (in
//! [`capture_settings`](crate::capture_settings)), and the language.

use rustmas_webapi_client::{ParameterValue, RustmasApiClient};
use web_sys::{DragEvent, FormData, HtmlElement, HtmlFormElement, HtmlInputElement, MouseEvent};
use webapi_model::capture::CaptureView;
use yew::{Callback, Html, Properties, UseReducerHandle, html};
use yew_router::prelude::{Navigator, Routable, use_navigator};

use crate::{
    Route,
    capture_settings::{CaptureList, CapturePage, ReviewPage},
    controls::ParameterControl,
    i18n::{self, use_language_choice, use_t},
    icons,
    notify::use_notifier,
    schedule::ScheduleSettings,
    state::{Action, AppState, Ops},
    window,
};

/// The sections: route and message of the name.
pub const SECTIONS: [(&str, &str); 5] = [
    ("schedule", "settings-schedule"),
    ("events", "settings-events"),
    ("animations", "settings-animations"),
    ("captures", "settings-captures"),
    ("language", "settings-language"),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    /// One of [`SECTIONS`].
    Section(String),
    /// The capture with this ID.
    Capture(String),
    /// A view of a capture: its detections, or the trunk of the tree.
    View {
        id: String,
        view: CaptureView,
        trunk: bool,
    },
}

impl Page {
    pub fn section(id: &str) -> Self {
        Page::Section(id.to_owned())
    }

    /// The section it belongs to.
    fn section_id(&self) -> &str {
        match self {
            Page::Section(id) => id,
            Page::Capture(_) | Page::View { .. } => "captures",
        }
    }

    /// Tells pages apart, so that a new one starts at its top.
    fn key(&self) -> String {
        match self {
            Page::Section(id) => id.clone(),
            Page::Capture(id) => format!("captures/{id}"),
            // Going from view to view is not another page.
            Page::View { id, .. } => format!("captures/{id}/view"),
        }
    }
}

#[derive(Properties, PartialEq)]
pub struct SettingsProps {
    pub page: Page,
    pub state: UseReducerHandle<AppState>,
    pub ops: Ops,
}

/// A link to a route of the app, kept in the page (the scene keeps running).
pub fn route_link(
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
    let t = use_t();
    let close = {
        let navigator = navigator.clone();
        Callback::from(move |_: MouseEvent| navigator.push(&Route::Home))
    };
    let section = props.page.section_id();

    // On a phone the names don't fit, and scroll.
    let nav = yew::use_node_ref();
    yew::use_effect_with((section.to_owned(), t.locale().clone()), {
        let nav = nav.clone();
        move |_| {
            if let Some(nav) = nav.cast::<HtmlElement>()
                && let Ok(Some(chosen)) = nav.query_selector(".item.sel")
            {
                let (nav_box, item) = (
                    nav.get_bounding_client_rect(),
                    chosen.get_bounding_client_rect(),
                );
                let middle = |rect: &web_sys::DomRect| rect.left() + rect.width() / 2.0;
                let by = middle(&item) - middle(&nav_box);
                nav.set_scroll_left(nav.scroll_left() + by as i32);
            }
        }
    });

    let body = match &props.page {
        Page::Capture(id) => html! { <CapturePage id={id.clone()} state={props.state.clone()} /> },
        Page::View { id, view, trunk } => html! {
            <ReviewPage id={id.clone()} view={*view} trunk={*trunk} state={props.state.clone()} />
        },
        Page::Section(id) => match id.as_str() {
            "animations" => html! { <AnimationsSettings state={props.state.clone()} /> },
            "captures" => html! { <CaptureList state={props.state.clone()} /> },
            "language" => html! { <LanguageSettings /> },
            "events" => html! {
                <EventsSettings state={props.state.clone()} ops={props.ops.clone()} />
            },
            _ => html! {
                <ScheduleSettings state={props.state.clone()} ops={props.ops.clone()} />
            },
        },
    };
    html! {
        <div class="settings window">
            { window::tab(&t.t("settings"), Some((close, t.t("settings-close")))) }
            <nav class="snav" ref={nav} aria-label={t.t("settings-sections")}>
                { route_link(&navigator, Route::Home, "btn plain back", false,
                    html! { <>{ icons::chevron_left() }{ t.t("settings-back") }</> }) }
                <h2 class="sr-only">{ t.t("settings") }</h2>
                { for SECTIONS.iter().map(|(id, label)| {
                    let on = section == *id;
                    route_link(&navigator, Route::Settings { section: id.to_string() },
                        if on { "item sel" } else { "item" }, on, html! { { t.t(label) } })
                }) }
            </nav>
            <div class="scroll settings-body" key={props.page.key()}>{ body }</div>
        </div>
    }
}

#[derive(Properties, PartialEq)]
struct EventsSettingsProps {
    state: UseReducerHandle<AppState>,
    ops: Ops,
}

#[yew::function_component(EventsSettings)]
fn events_settings(props: &EventsSettingsProps) -> Html {
    let api = yew::use_context::<RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let t = use_t();
    let state = &props.state;

    yew::use_effect_with((), {
        let ops = props.ops.clone();
        let live = state.live;
        move |_| {
            if !live {
                ops.load_event_sources();
            }
        }
    });

    let restart = {
        let api = api.clone();
        let notify = notify.clone();
        let t = t.clone();
        Callback::from(move |_| {
            let (api, notify, t) = (api.clone(), notify.clone(), t.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match api.restart_events().await {
                    Ok(()) => notify.info(t.t("events-restarted")),
                    Err(e) => notify.failure(&t.t("error-events-restart"), &e),
                }
            });
        })
    };

    let on_change = |generator: String, parameter: String| {
        let ops = props.ops.clone();
        Callback::from(move |(value, done): (ParameterValue, bool)| {
            ops.change_event_param(generator.clone(), parameter.clone(), value, done);
        })
    };

    let cards = match &state.generators {
        None => html! { <p class="note">{ t.t("events-loading") }</p> },
        Some(generators) => {
            let shown: Vec<_> = generators
                .iter()
                .filter(|g| !g.schema.parameters.is_empty())
                .map(|g| i18n::event_source(&t, g))
                .collect();
            if shown.is_empty() {
                html! { <p class="note">{ t.t("events-none") }</p> }
            } else {
                html! {
                    <div class="cards">
                        { for shown.into_iter().map(|generator| html! {
                            <div class="card" key={generator.id.clone()}>
                                <h4>{ &generator.name }</h4>
                                { for generator.schema.parameters.iter().map(|schema| html! {
                                    <ParameterControl key={schema.id.clone()} schema={schema.clone()}
                                        value={state.events.get(&generator.id, &schema.id).cloned()}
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
                    <h3>{ t.t("events-title") }</h3>
                    <p>{ t.t("events-intro") }</p>
                </div>
                <button type="button" class="btn" onclick={restart}>
                    { icons::rotate() }{ t.t("events-restart") }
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
    let t = use_t();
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
        let t = t.clone();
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
            let (api, notify, state, file, busy, t) = (
                api.clone(),
                notify.clone(),
                state.clone(),
                file.clone(),
                busy.clone(),
                t.clone(),
            );
            wasm_bindgen_futures::spawn_local(async move {
                match api.install_animation(form.1).await {
                    Ok(animations) => {
                        state.dispatch(Action::AnimationsChanged(animations));
                        notify.info(t.t_args("done-install", &[("name", name.as_str().into())]));
                        form.0.reset();
                        file.set(None);
                    }
                    Err(e) => notify.failure(
                        &t.t_args("error-install", &[("name", name.as_str().into())]),
                        &e,
                    ),
                }
                busy.set(false);
            });
        })
    };

    let refresh = {
        let api = api.clone();
        let notify = notify.clone();
        let state = props.state.clone();
        let t = t.clone();
        Callback::from(move |_| {
            let (api, notify, state, t) = (api.clone(), notify.clone(), state.clone(), t.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match api.discover_animations().await {
                    Ok(animations) => {
                        notify.info(t.t_args("done-found", &[("count", animations.len().into())]));
                        state.dispatch(Action::AnimationsChanged(animations));
                    }
                    Err(e) => notify.failure(&t.t("error-refresh"), &e),
                }
            });
        })
    };

    let remove = |id: String, name: String| {
        let api = api.clone();
        let notify = notify.clone();
        let state = props.state.clone();
        let asking = asking.clone();
        let t = t.clone();
        Callback::from(move |_| {
            let (api, notify, state, asking, t) = (
                api.clone(),
                notify.clone(),
                state.clone(),
                asking.clone(),
                t.clone(),
            );
            let (id, name) = (id.clone(), name.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match api.remove_animation(id).await {
                    Ok(animations) => {
                        state.dispatch(Action::AnimationsChanged(animations));
                        notify.info(t.t_args("done-remove", &[("name", name.as_str().into())]));
                    }
                    Err(e) => notify.failure(
                        &t.t_args("error-remove", &[("name", name.as_str().into())]),
                        &e,
                    ),
                }
                asking.set(None);
            });
        })
    };

    let animations = props.state.translated_animations();
    let animations = animations.as_deref();
    let label = (*file).clone().unwrap_or_else(|| t.t("install-choose"));

    html! {
        <>
            <div class="section-head">
                <div>
                    <h3>{ t.t("install-title") }</h3>
                    <p>{ t.t("install-intro") }</p>
                </div>
            </div>
            <form ref={form_ref} onsubmit={install} style="display: contents">
                <label class={if *over { "dropzone over" } else { "dropzone" }}
                    {ondragover} {ondragleave} {ondrop}>
                    { icons::upload() }
                    <span class="text">
                        <b>{ label }</b><br />
                        <span class="hint">{ t.t("install-drop") }</span>
                    </span>
                    <input ref={input_ref} type="file" name="file" accept=".crab" {onchange} />
                </label>
                <div class="right">
                    <button type="submit" class="btn gold" disabled={file.is_none() || *busy}>
                        { if *busy { t.t("install-busy") } else { t.t("install-button") } }
                    </button>
                </div>
            </form>
            <div class="section-head">
                <div>
                    <h3>{ t.t("installed-title") }</h3>
                    <p>{
                        match animations {
                            Some(a) => t.t_args("installed-count", &[("count", a.len().into())]),
                            None => t.t("loading"),
                        }
                    }</p>
                </div>
                <button type="button" class="btn" onclick={refresh}>
                    { icons::rotate() }{ t.t("installed-refresh") }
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
                                    { t.t("installed-remove") }
                                </button>
                                <button type="button" class="btn plain" onclick={keep}>
                                    { t.t("installed-keep") }
                                </button>
                            } else {
                                <button type="button" class="btn ico plain"
                                    aria-label={t.t_args("installed-remove-label",
                                        &[("name", animation.name.as_str().into())])}
                                    title={t.t("installed-remove")}
                                    onclick={ask}>{ icons::trash() }</button>
                            }
                        </li>
                    }
                }) }
            </ul>
        </>
    }
}

#[yew::function_component(LanguageSettings)]
fn language_settings() -> Html {
    let t = use_t();
    let choice = use_language_choice();
    let languages = i18n::languages();
    let browser = i18n::browser_locale();
    let browser_name = languages
        .iter()
        .find(|(code, _)| *code == browser.code())
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| browser.code().to_owned());
    let options = std::iter::once((
        None,
        t.t_args("language-automatic", &[("language", browser_name.into())]),
    ))
    .chain(
        languages
            .into_iter()
            .map(|(code, name)| (Some(code.to_owned()), name)),
    );

    html! {
        <>
            <div class="section-head">
                <div>
                    <h3>{ t.t("language-title") }</h3>
                    <p>{ t.t("language-intro") }</p>
                </div>
            </div>
            <div class="languages" role="radiogroup" aria-label={t.t("language-title")}>
                { for options.map(|(code, name)| {
                    let on = choice.choice == code;
                    let lang = code.clone();
                    let onclick = {
                        let set = choice.set.clone();
                        Callback::from(move |_| set.emit(code.clone()))
                    };
                    html! {
                        <button type="button" role="radio" aria-checked={on.to_string()}
                            class={if on { "item sel" } else { "item" }} {lang} {onclick}>
                            <span class={if on { "dot on" } else { "dot" }} aria-hidden="true"></span>
                            { name }
                        </button>
                    }
                }) }
            </div>
        </>
    }
}
