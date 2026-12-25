//! The list of the captures.

use std::cmp::Reverse;

use webapi_model::capture::CaptureSessionSummary;
use yew::{Callback, Html, Properties, UseReducerHandle, html};
use yew_router::prelude::use_navigator;

use super::{Ask, Changes, apply_button, is_damaged, texts, use_captures, use_changes};
use crate::{Route, i18n::use_t, settings::route_link, state::AppState};

#[derive(Properties, PartialEq)]
pub struct CaptureListProps {
    pub state: UseReducerHandle<AppState>,
}

#[yew::function_component(CaptureList)]
pub fn capture_list(props: &CaptureListProps) -> Html {
    let t = use_t();
    let navigator = use_navigator().expect("a router");
    let captures = use_captures(props.state.captures, props.state.live);
    let changes = use_changes(captures.refresh.clone());
    let archived_shown = yew::use_state(|| false);
    let asking = yew::use_state(|| None::<String>);

    let head = html! {
        <div class="section-head">
            <div>
                <h3>{ t.t("captures-title") }</h3>
                <p>{ t.t("captures-intro") }</p>
            </div>
        </div>
    };
    let problem = captures.problem.as_ref().map(|problem| {
        html! {
            <p class="note" role="alert">{ format!("{}: {problem}", t.t("error-captures-load")) }</p>
        }
    });
    let Some(list) = &captures.list else {
        return html! {
            <>
                { head }
                { problem.unwrap_or_else(|| html! { <p class="note">{ t.t("loading") }</p> }) }
            </>
        };
    };

    let mut shown: Vec<&CaptureSessionSummary> = list
        .sessions
        .iter()
        .filter(|capture| !capture.archived || *archived_shown)
        .collect();
    // The list is oldest first, and sorting keeps the order of equal ones.
    shown.reverse();
    shown.sort_by_key(|capture| (Reverse(capture.usage.is_in_use()), capture.archived));
    let archived = list.sessions.iter().filter(|c| c.archived).count();
    let example_in_use = matches!(&props.state.points, Some(points) if points.session.is_none());

    let entry = |capture: &CaptureSessionSummary| {
        let class = if capture.usage.is_in_use() {
            "capture used"
        } else {
            "capture"
        };
        let open = Route::Capture {
            id: capture.id.clone(),
        };
        let actions = if !is_damaged(capture) {
            html! {
                <>
                    { apply_button(&changes, capture, &captures) }
                    { route_link(&navigator, open, "btn", false, html! {
                        <>{ t.t("capture-open") }<span class="sr-only">{ format!(" {}", texts::title(&t, capture)) }</span></>
                    }) }
                </>
            }
        } else if capture.usage.is_in_use() {
            html! {}
        } else if asking.as_deref() == Some(capture.id.as_str()) {
            let on_answer = {
                let (asking, changes, id) = (asking.clone(), changes.clone(), capture.id.clone());
                Callback::from(move |yes| {
                    if yes {
                        delete(&changes, &id);
                    }
                    asking.set(None);
                })
            };
            html! {
                <Ask question={t.t("capture-delete-damaged-question")} {on_answer}
                    confirm={t.t("capture-delete")} keep={t.t("installed-keep")} />
            }
        } else {
            let onclick = {
                let (asking, id) = (asking.clone(), capture.id.clone());
                Callback::from(move |_| asking.set(Some(id.clone())))
            };
            html! {
                <button type="button" class="btn danger" disabled={*changes.busy} {onclick}>
                    { t.t("capture-delete-ask") }
                </button>
            }
        };
        html! {
            <li {class} key={capture.id.clone()}>
                <div class="what">
                    <div class="title">
                        <span>{ texts::title(&t, capture) }</span>{ texts::marks(&t, capture) }
                    </div>
                    <div class="meta">{ texts::meta(&t, capture) }</div>
                    if let Some(description) = &capture.description {
                        <div class="meta description">{ description }</div>
                    }
                    if let Some(problem) = &capture.problem {
                        <div class="meta">{ problem }</div>
                    }
                </div>
                <div class="actions">{ actions }</div>
            </li>
        }
    };

    let total: u64 = list.sessions.iter().map(|c| c.size_bytes).sum();
    let mut space = vec![("used", texts::size(&t, total).into())];
    let space = match list.available_space_bytes {
        Some(free) => {
            space.push(("free", texts::size(&t, free).into()));
            t.t_args("captures-space", &space)
        }
        None => t.t_args("captures-space-used", &space),
    };
    let toggle = {
        let archived_shown = archived_shown.clone();
        Callback::from(move |_| archived_shown.set(!*archived_shown))
    };

    html! {
        <>
            { head }
            { problem }
            if example_in_use {
                <p class="note">{ t.t("captures-example") }</p>
            }
            if list.sessions.is_empty() {
                <p class="note">{ t.t("captures-none") }</p>
            }
            <ul class="captures">{ for shown.into_iter().map(entry) }</ul>
            <div class="section-head">
                <p class="note">{ space }</p>
                if archived > 0 {
                    <button type="button" class="btn plain" aria-expanded={archived_shown.to_string()}
                        onclick={toggle}>
                        if *archived_shown {
                            { t.t("captures-hide-archived") }
                        } else {
                            { t.t_args("captures-show-archived", &[("count", archived.into())]) }
                        }
                    </button>
                }
            </div>
        </>
    }
}

fn delete(changes: &Changes, id: &str) {
    let id = id.to_owned();
    changes.run(
        "error-capture-delete",
        Some("done-capture-delete"),
        async move |api| api.delete_session(&id).await,
        |()| {},
    );
}
