//! Settings → Captures: the captures, which tell where the lights are, and one of them.
//!
//! What the backend has is asked for again whenever the shared state says that it has changed. A
//! capture which holds the lights is only ever looked at through the list: a request for the capture
//! itself would keep it from giving the lights back when nobody continues it.

mod detail;
mod list;
mod plot;
mod review;
mod texts;
mod trunk;

use std::{cell::Cell, future::Future, rc::Rc};

use gloo_timers::callback::Interval;
use rustmas_webapi_client::capture::{CaptureClient, CaptureClientError};
use webapi_model::capture::{
    CaptureRecalculation, CaptureSessionList, CaptureSessionState, CaptureSessionSummary,
};
use yew::{Callback, Html, UseStateHandle, html};

pub use detail::CapturePage;
pub use list::CaptureList;
pub use review::ReviewPage;

use crate::{
    i18n::{Translator, use_t},
    notify::{Notifier, use_notifier},
};

/// How often the list is asked for while something is going on, and while nothing tells of changes.
const POLL_MS: u32 = 2000;

/// The client of the capture API, as a context.
#[derive(Clone)]
pub struct CaptureApi(Rc<CaptureClient>);

impl CaptureApi {
    pub fn new(client: CaptureClient) -> Self {
        Self(Rc::new(client))
    }
}

impl PartialEq for CaptureApi {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for CaptureApi {
    type Target = CaptureClient;

    fn deref(&self) -> &CaptureClient {
        &self.0
    }
}

#[yew::hook]
pub fn use_capture_api() -> CaptureApi {
    yew::use_context::<CaptureApi>().expect("a capture client to be provided")
}

/// Runs a request, unless `cancelled` is set by the time it is answered.
fn ask<T: 'static>(
    request: impl Future<Output = T> + 'static,
    answered: impl FnOnce(T) + 'static,
) -> impl FnOnce() {
    let cancelled = Rc::new(Cell::new(false));
    {
        let cancelled = cancelled.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let answer = request.await;
            if !cancelled.get() {
                answered(answer);
            }
        });
    }
    move || cancelled.set(true)
}

/// The list of the captures.
#[derive(Clone, PartialEq)]
struct Captures {
    /// `None` until loaded.
    list: Option<Rc<CaptureSessionList>>,
    /// Why it couldn't be loaded the last time.
    problem: Option<String>,
    /// Asks for it again.
    refresh: Callback<()>,
}

impl Captures {
    fn find(&self, id: &str) -> Option<&CaptureSessionSummary> {
        self.list.as_ref()?.sessions.iter().find(|c| c.id == id)
    }
}

/// Follows the list. `changes` counts the changes the shared state has told of, `live` whether it
/// tells of any.
#[yew::hook]
fn use_captures(changes: Option<u64>, live: bool) -> Captures {
    let api = use_capture_api();
    let list = yew::use_state(|| None::<Rc<CaptureSessionList>>);
    let problem = yew::use_state(|| None::<String>);
    let round = yew::use_state(|| 0u32);
    // The callbacks outlive the render they were made in.
    let rounds = yew::use_mut_ref(|| 0u32);
    let refresh = {
        let round = round.setter();
        yew::use_callback((), move |(), ()| {
            let mut rounds = rounds.borrow_mut();
            *rounds += 1;
            round.set(*rounds);
        })
    };

    yew::use_effect_with((changes, *round), {
        let (list, problem) = (list.clone(), problem.clone());
        move |_| {
            ask(
                async move { api.list_sessions().await },
                move |answer| match answer {
                    Ok(answer) => {
                        problem.set(None);
                        list.set(Some(Rc::new(answer)));
                    }
                    Err(e) => problem.set(Some(e.to_string())),
                },
            )
        }
    });

    let busy = list.as_ref().is_some_and(|list| {
        list.sessions
            .iter()
            .any(|c| is_recalculating(c) || is_active(c))
    });
    yew::use_effect_with(busy || !live || problem.is_some(), {
        let refresh = refresh.clone();
        move |poll| {
            let interval = poll.then(|| Interval::new(POLL_MS, move || refresh.emit(())));
            move || drop(interval)
        }
    });

    Captures {
        list: (*list).clone(),
        problem: (*problem).clone(),
        refresh,
    }
}

fn is_active(capture: &CaptureSessionSummary) -> bool {
    capture.state == CaptureSessionState::Active
}

fn is_damaged(capture: &CaptureSessionSummary) -> bool {
    capture.state == CaptureSessionState::Damaged
}

fn is_recalculating(capture: &CaptureSessionSummary) -> bool {
    matches!(
        capture.recalculation,
        Some(CaptureRecalculation::Running { .. })
    )
}

/// Requests which change something. One at a time, with a message about the outcome.
#[derive(Clone)]
struct Changes {
    api: CaptureApi,
    notify: Notifier,
    t: Translator,
    busy: UseStateHandle<bool>,
    refresh: Callback<()>,
}

#[yew::hook]
fn use_changes(refresh: Callback<()>) -> Changes {
    Changes {
        api: use_capture_api(),
        notify: use_notifier(),
        t: use_t(),
        busy: yew::use_state(|| false),
        refresh,
    }
}

impl Changes {
    /// Reports a request which failed: `action` is the message saying what was tried.
    fn failed(&self, action: &str, error: &CaptureClientError) {
        let action = self.t.t(action);
        log::error!("{action}: {error}");
        self.notify.error(format!("{action}: {error}"));
    }

    /// Sends a request. `action` is the message for its failure, `done` for its success.
    fn run<T: 'static, F: Future<Output = Result<T, CaptureClientError>>>(
        &self,
        action: &'static str,
        done: Option<&'static str>,
        request: impl FnOnce(CaptureApi) -> F + 'static,
        then: impl FnOnce(T) + 'static,
    ) {
        if *self.busy {
            return;
        }
        self.busy.set(true);
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match request(this.api.clone()).await {
                Ok(answer) => {
                    if let Some(done) = done {
                        this.notify.info(this.t.t(done));
                    }
                    then(answer);
                }
                Err(e) => this.failed(action, &e),
            }
            this.busy.set(false);
            this.refresh.emit(());
        });
    }

    /// Makes a capture the one in use. `active` is whether another one holds the lights, which is
    /// what the backend would refuse this for.
    fn apply(&self, id: &str, active: bool) {
        if active {
            self.notify
                .reserved(format!("{}.", self.t.t("error-capture-apply")));
            return;
        }
        let id = id.to_owned();
        self.run(
            "error-capture-apply",
            Some("done-capture-apply"),
            async move |api| api.apply_session(&id).await,
            |_| {},
        );
    }
}

/// The button which makes a capture the one in use, unless it is that already.
fn apply_button(
    changes: &Changes,
    capture: &CaptureSessionSummary,
    captures: &Captures,
) -> Option<Html> {
    use webapi_model::capture::CaptureUsage::*;
    let label = match capture.usage {
        InUse => return None,
        InUseChanged => "capture-apply-changes",
        Unused => "capture-use",
    };
    if !capture.complete || capture.archived || is_damaged(capture) {
        return None;
    }
    let others = captures.list.as_ref().map(|list| list.sessions.iter());
    let held = others.is_some_and(|mut others| others.any(|c| is_active(c) && c.id != capture.id));
    let onclick = {
        let (changes, id) = (changes.clone(), capture.id.clone());
        Callback::from(move |_| changes.apply(&id, held))
    };
    let gold = capture.usage == InUseChanged;
    Some(html! {
        <button type="button" class={if gold { "btn gold" } else { "btn" }} {onclick}
            disabled={*changes.busy || is_recalculating(capture) || is_active(capture)}>
            { changes.t.t(label) }
        </button>
    })
}

/// A question in place of the button which it is about.
#[derive(yew::Properties, PartialEq)]
struct AskProps {
    question: String,
    confirm: String,
    keep: String,
    on_answer: Callback<bool>,
    #[prop_or_default]
    disabled: bool,
}

#[yew::function_component(Ask)]
fn ask_first(props: &AskProps) -> Html {
    let answer = |yes: bool| props.on_answer.reform(move |_: web_sys::MouseEvent| yes);
    // Where the button was which has been used, for keyboards.
    let keep = yew::use_node_ref();
    yew::use_effect_with((), {
        let keep = keep.clone();
        move |()| {
            if let Some(keep) = keep.cast::<web_sys::HtmlElement>() {
                let _ = keep.focus();
            }
        }
    });
    html! {
        <div class="ask" role="group" aria-label={props.question.clone()}>
            <strong>{ &props.question }</strong>
            <div class="row">
                <button type="button" class="btn danger" disabled={props.disabled}
                    onclick={answer(true)}>{ &props.confirm }</button>
                <button type="button" class="btn plain" ref={keep} onclick={answer(false)}>
                    { &props.keep }
                </button>
            </div>
        </div>
    }
}
