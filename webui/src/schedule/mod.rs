//! Settings → Schedule: what plays when. The rules are only applied and checked in the backend: the
//! week and the editor show what its preview answers.

mod dates;
mod editor;
mod status;
mod texts;
mod week;

use std::{cell::RefCell, rc::Rc};

use gloo_timers::callback::{Interval, Timeout};
use rustmas_webapi_client::{
    RustmasApiClient,
    schedule::{PreviewScheduleRequest, ReplaceScheduleRequest, Rule, Schedule, SchedulePreview},
};
use web_sys::HtmlElement;
use yew::{Callback, Html, Properties, UseReducerHandle, html};

pub use self::status::ScheduleStatus;
use self::{
    editor::{Draft, Editor},
    texts::Names,
    week::Week,
};
use crate::{
    i18n::use_t,
    icons,
    notify::use_notifier,
    state::{AppState, Ops},
};

/// How often the week moves on.
const REFRESH_MS: u32 = 60_000;

/// The schedule shown, with changes which the backend may not have yet.
#[derive(Default)]
struct Store {
    schedule: Option<Schedule>,
    /// There are changes to send.
    unsent: bool,
    sending: bool,
}

/// A change of the rules, whatever they are by then.
type Change = Box<dyn FnOnce(&mut Vec<Rule>)>;

type Shared = Rc<RefCell<Store>>;

/// Loads something again whenever `deps` change, and shows only the latest answer.
#[yew::hook]
fn use_latest<D, F>(deps: D, load: F)
where
    D: PartialEq + 'static,
    F: AsyncFnOnce() + 'static,
{
    yew::use_effect_with(deps, move |_| {
        let (load, handle) = futures_util::future::abortable(async move { load().await });
        wasm_bindgen_futures::spawn_local(async move {
            let _ = load.await;
        });
        move || handle.abort()
    });
}

fn focus(id: &str) {
    if let Some(element) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(id))
        .and_then(|e| wasm_bindgen::JsCast::dyn_into::<HtmlElement>(e).ok())
    {
        let _ = element.focus();
    }
}

const ADD: &str = "schedule-add";

#[derive(Properties, PartialEq)]
pub struct ScheduleSettingsProps {
    pub state: UseReducerHandle<AppState>,
    pub ops: Ops,
}

#[yew::function_component(ScheduleSettings)]
pub fn schedule_settings(props: &ScheduleSettingsProps) -> Html {
    let api = yew::use_context::<RustmasApiClient>().expect("an API client");
    let notify = use_notifier();
    let t = use_t();
    let state = &props.state;
    let store = (*yew::use_memo((), |_| Shared::default())).clone();
    let update = yew::use_force_update();
    let preview = yew::use_state(|| None::<SchedulePreview>);
    let editing = yew::use_state(|| None::<Draft>);
    // Grows when the schedule has to be loaded again, or its preview.
    let reload = yew::use_state(|| 0u64);
    let changed = yew::use_state(|| 0u64);
    let minute = yew::use_state(|| 0u32);

    yew::use_effect_with((), {
        let minute = minute.clone();
        move |_| {
            let count = std::cell::Cell::new(0);
            let ticks = Interval::new(REFRESH_MS, move || {
                count.set(count.get() + 1);
                minute.set(count.get());
            });
            move || drop(ticks)
        }
    });

    use_latest((state.schedule_revision, *reload), {
        let (api, notify, t) = (api.clone(), notify.clone(), t.clone());
        let (store, update, changed) = (store.clone(), update.clone(), changed.clone());
        async move || match api.get_schedule().await {
            Ok(schedule) => {
                {
                    let mut store = store.borrow_mut();
                    let newer = store
                        .schedule
                        .as_ref()
                        .is_some_and(|known| known.revision > schedule.revision);
                    // Changes being sent are newer, and the answer to them is still to come.
                    if newer || store.unsent || store.sending {
                        return;
                    }
                    store.schedule = Some(schedule);
                }
                update.force_update();
                changed.set(js_sys::Date::now() as u64);
            }
            Err(e) => notify.failure(&t.t("error-schedule-load"), &e),
        }
    });

    // Also when other animations are installed or playlists renamed.
    let on = (
        (*changed, *minute),
        state.schedule_revision,
        state.playlists_revision,
    );
    use_latest(on, {
        let (api, preview) = (api.clone(), preview.clone());
        async move || match api
            .preview_schedule(&PreviewScheduleRequest::default())
            .await
        {
            Ok(answer) => preview.set(Some(answer)),
            // The list can be used without it.
            Err(e) => log::error!("Couldn't load the preview of the schedule: {e}"),
        }
    });

    // Changes the rules here at once, and sends them. Quick clicks don't wait for each other.
    let change = {
        let (api, notify, t) = (api.clone(), notify.clone(), t.clone());
        let (store, update, changed) = (store.clone(), update.clone(), changed.clone());
        let reload = reload.clone();
        Rc::new(move |change: Change, done: Option<String>| {
            {
                let mut store = store.borrow_mut();
                let Some(schedule) = &mut store.schedule else {
                    return;
                };
                change(&mut schedule.rules);
                store.unsent = true;
                if std::mem::replace(&mut store.sending, true) {
                    drop(store);
                    return update.force_update();
                }
            }
            update.force_update();
            let (api, notify, t) = (api.clone(), notify.clone(), t.clone());
            let (store, update, changed) = (store.clone(), update.clone(), changed.clone());
            let reload = reload.clone();
            wasm_bindgen_futures::spawn_local(async move {
                loop {
                    let request = {
                        let mut store = store.borrow_mut();
                        let unsent = std::mem::take(&mut store.unsent);
                        match store.schedule.as_ref().filter(|_| unsent) {
                            Some(schedule) => ReplaceScheduleRequest {
                                revision: schedule.revision,
                                rules: schedule.rules.clone(),
                            },
                            None => {
                                store.sending = false;
                                break;
                            }
                        }
                    };
                    match api.replace_schedule(&request).await {
                        Ok(answer) => {
                            let mut store = store.borrow_mut();
                            let unsent = store.unsent;
                            if let Some(schedule) = &mut store.schedule {
                                schedule.revision = answer.revision;
                                if !unsent {
                                    *schedule = answer;
                                }
                            }
                        }
                        Err(e) => {
                            {
                                let mut store = store.borrow_mut();
                                store.unsent = false;
                                store.sending = false;
                            }
                            if e.is_stale() {
                                notify.error(t.t("error-schedule-stale"));
                            } else {
                                notify.failure(&t.t("error-schedule-change"), &e);
                            }
                            // As it is in the backend.
                            return reload.set(js_sys::Date::now() as u64);
                        }
                    }
                }
                if let Some(done) = done {
                    notify.info(done);
                }
                update.force_update();
                changed.set(js_sys::Date::now() as u64);
            });
        })
    };

    let follow = {
        let (api, notify, t) = (api.clone(), notify.clone(), t.clone());
        let (store, update, reload) = (store.clone(), update.clone(), reload.clone());
        move |followed: bool| {
            if let Some(schedule) = &mut store.borrow_mut().schedule {
                schedule.followed = followed;
            }
            update.force_update();
            let (api, notify, t, reload) = (api.clone(), notify.clone(), t.clone(), reload.clone());
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(e) = api.follow_schedule(followed).await {
                    notify.failure(&t.t("error-schedule-change"), &e);
                    reload.set(js_sys::Date::now() as u64);
                }
            });
        }
    };

    // The focus goes back to the button which opened the editor.
    let opened_by = yew::use_mut_ref(|| None::<String>);
    yew::use_effect_with(editing.is_some(), {
        let opened_by = opened_by.clone();
        move |&editing| {
            if !editing && let Some(id) = opened_by.borrow_mut().take() {
                Timeout::new(0, move || focus(&id)).forget();
            }
        }
    });

    let names = Names::new(state);
    let intro = html! { <p>{ t.t("schedule-intro") }</p> };
    let schedule = store.borrow().schedule.clone();
    let Some(schedule) = schedule else {
        return html! {
            <>
                <div class="section-head"><div><h3>{ t.t("schedule") }</h3>{ intro }</div></div>
                <p class="note">{ t.t("schedule-loading") }</p>
            </>
        };
    };

    if let Some(draft) = &*editing {
        let close = {
            let editing = editing.clone();
            Callback::from(move |()| editing.set(None))
        };
        // The rule may be elsewhere by now, or changed by someone else.
        let place = {
            let (store, original) = (store.clone(), draft.original.clone());
            move || {
                let store = store.borrow();
                let rules = &store.schedule.as_ref()?.rules;
                let (index, original) = original.as_ref()?;
                if rules.get(*index) == Some(original) {
                    return Some(*index);
                }
                rules.iter().position(|rule| rule == original)
            }
        };
        let is_new = draft.original.is_none();
        let gone = {
            let (notify, t, close) = (notify.clone(), t.clone(), close.clone());
            move || {
                notify.error(t.t("error-schedule-stale"));
                close.emit(());
            }
        };
        let on_save = {
            let (change, close, t) = (change.clone(), close.clone(), t.clone());
            let (place, gone, follow) = (place.clone(), gone.clone(), follow.clone());
            let first = schedule.rules.is_empty() && !schedule.followed;
            Callback::from(move |rule: Rule| {
                let done = Some(t.t("done-schedule-save"));
                if is_new {
                    // At the top, so that a special date wins.
                    change(Box::new(move |rules| rules.insert(0, rule)), done);
                    if first {
                        follow(true);
                    }
                } else if let Some(index) = place() {
                    change(Box::new(move |rules| rules[index] = rule), done);
                } else {
                    return gone();
                }
                close.emit(());
            })
        };
        let on_delete = (!is_new).then(|| {
            let (change, close, t) = (change.clone(), close.clone(), t.clone());
            let opened_by = opened_by.clone();
            Callback::from(move |()| {
                let Some(index) = place() else {
                    return gone();
                };
                let done = Some(t.t("done-schedule-delete"));
                change(Box::new(move |rules| drop(rules.remove(index))), done);
                *opened_by.borrow_mut() = Some(ADD.into());
                close.emit(());
            })
        });
        let today = preview
            .as_ref()
            .map(|p| dates::date_of(&p.now).to_owned())
            .unwrap_or_default();
        return html! {
            <Editor draft={draft.clone()} rules={schedule.rules.clone()} {names} {today}
                {on_save} {on_delete} on_close={close} />
        };
    }

    let open = |index: Option<usize>, by: String| {
        let (editing, opened_by) = (editing.clone(), opened_by.clone());
        let draft = match index {
            Some(index) => Some(Draft::of(index, schedule.rules[index].clone())),
            None => names.first().map(Draft::new),
        };
        Callback::from(move |()| {
            *opened_by.borrow_mut() = Some(by.clone());
            editing.set(draft.clone());
        })
    };
    let add = {
        let open = open(None, ADD.into());
        html! {
            <button type="button" id={ADD} class="btn gold" onclick={open.reform(|_| ())}>
                { icons::plus() }{ t.t("schedule-add") }
            </button>
        }
    };

    if schedule.rules.is_empty() {
        return html! {
            <>
                <div class="section-head"><div><h3>{ t.t("schedule") }</h3>{ intro }</div></div>
                <div class="empty">
                    <p><b>{ t.t("schedule-empty") }</b></p>
                    <p class="small">{ t.t("schedule-empty-about") }</p>
                    { add }
                </div>
            </>
        };
    }

    let scheduled = schedule.followed && schedule.rules.iter().any(|rule| rule.enabled);
    let now_rule = preview.as_ref().filter(|_| scheduled).and_then(|p| {
        let applies = |w: &&rustmas_webapi_client::schedule::Window| {
            (w.start.as_str()..w.end.as_str()).contains(&p.now.as_str())
        };
        p.windows.iter().find(applies).map(|w| w.rule)
    });
    let on_follow = {
        let followed = schedule.followed;
        Callback::from(move |_: yew::Event| follow(!followed))
    };
    let info = if !schedule.followed {
        html! { <div class="info warn">{ t.t("schedule-paused") }</div> }
    } else if !scheduled {
        html! { <div class="info warn">{ t.t("schedule-all-off") }</div> }
    } else {
        let held = state.following.held;
        let playing = match (state.current_name(), held) {
            (Some(name), true) => format!("{name}: "),
            (Some(name), false) => t.t_args("schedule-playing", &[("name", name.into())]) + " ",
            (None, _) => t.t("schedule-dark") + " ",
        };
        let go_back = {
            let ops = props.ops.clone();
            Callback::from(move |_| ops.return_to_schedule())
        };
        html! {
            <div class={if held { "info warn held-info" } else { "info" }}>
                <span class="grow">
                    { playing }<ScheduleStatus state={state.clone()} inline={held} />{ "." }
                </span>
                if held {
                    <button type="button" class="btn" onclick={go_back}>
                        { t.t("schedule-return") }
                    </button>
                }
            </div>
        }
    };
    let last = schedule.rules.len() - 1;
    let rules = schedule.rules.iter().enumerate().map(|(index, rule)| {
        let is_now = now_rule == Some(index);
        let class = yew::classes!(
            "rule",
            is_now.then_some("now"),
            (!rule.enabled).then_some("off")
        );
        let name = names.name(&rule.plays);
        let about = texts::rule(&t, rule);
        let swap = |with: usize| {
            let change = change.clone();
            Callback::from(move |_: yew::MouseEvent| {
                let up = with < index;
                change(
                    Box::new(move |rules| {
                        if index.max(with) < rules.len() {
                            rules.swap(index, with);
                        }
                    }),
                    None,
                );
                // The focus moves with it, so that it can go on.
                let id = |up: bool| format!("rule-{}-{with}", if up { "up" } else { "down" });
                let at_end = with == if up { 0 } else { last };
                // At once, for the next key press. That button is there already, and stays.
                focus(&id(up != at_end));
            })
        };
        let toggle = {
            let change = change.clone();
            let enabled = rule.enabled;
            Callback::from(move |_: yew::Event| {
                change(
                    Box::new(move |rules| {
                        if let Some(rule) = rules.get_mut(index) {
                            rule.enabled = !enabled;
                        }
                    }),
                    None,
                );
            })
        };
        let edit = format!("rule-edit-{index}");
        let open = open(Some(index), edit.clone());
        let label = |message: &str| format!("{}: {name}, {about}", t.t(message));
        html! {
            <li key={index} {class}>
                <span class="move">
                    <button type="button" class="btn plain" id={format!("rule-up-{index}")}
                        aria-label={label("schedule-up")} title={t.t("schedule-up")}
                        disabled={index == 0} onclick={swap(index.saturating_sub(1))}>
                        { icons::up() }
                    </button>
                    <button type="button" class="btn plain" id={format!("rule-down-{index}")}
                        aria-label={label("schedule-down")} title={t.t("schedule-down")}
                        disabled={index == last} onclick={swap((index + 1).min(last))}>
                        { icons::down() }
                    </button>
                </span>
                <span class="what">
                    <span class="ttl">
                        <span class="key" style={names.color(&rule.plays)} aria-hidden="true"></span>
                        { &name }
                        if is_now {
                            <span class="pill">{ t.t("schedule-now") }</span>
                        }
                    </span>
                    <span class="small">{ &about }</span>
                    if names.missing(&rule.plays) {
                        <span class="small">{ t.t("schedule-not-installed") }</span>
                    }
                </span>
                <span class="acts">
                    <label class="check-row">
                        <input type="checkbox" checked={rule.enabled} onchange={toggle}
                            aria-label={label("schedule-on")} />
                        { t.t("schedule-on") }
                    </label>
                    <button type="button" class="btn" id={edit} onclick={open.reform(|_| ())}
                        aria-label={label("schedule-edit")}>
                        { t.t("schedule-edit") }
                    </button>
                </span>
            </li>
        }
    });
    let on_rule = {
        let open: Vec<_> = (0..=last)
            .map(|index| open(Some(index), format!("rule-edit-{index}")))
            .collect();
        Callback::from(move |index: usize| {
            if let Some(open) = open.get(index) {
                open.emit(());
            }
        })
    };
    let zone = dates::foreign_zone(&schedule.time_zone);

    html! {
        <div class="schedule">
            <div class="section-head">
                <div>
                    <h3>{ t.t("schedule") }</h3>
                    { intro }
                    if let Some(zone) = zone {
                        <p class="small">{ t.t_args("schedule-zone", &[("zone", zone.into())]) }</p>
                    }
                </div>
                <label class="check-row">
                    <input type="checkbox" checked={schedule.followed} onchange={on_follow} />
                    <b>{ t.t("schedule-follow") }</b>
                </label>
            </div>
            { info }
            if let Some(preview) = &*preview {
                <div>
                    <h4 class="lbl">{ t.t("schedule-week") }</h4>
                    <Week preview={preview.clone()} rules={schedule.rules.clone()}
                        names={names.clone()} {on_rule} />
                </div>
            }
            <div>
                <div class="section-head times-head">
                    <div>
                        <h4 class="lbl">{ t.t("schedule-times") }</h4>
                        <span class="small">{ t.t("schedule-times-about") }</span>
                    </div>
                    { add }
                </div>
                <ol class="rules">{ for rules }</ol>
            </div>
        </div>
    }
}
