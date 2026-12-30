//! Toasts after actions, errors, and the banner shown while a capture session holds the lights.

use std::rc::Rc;

use gloo_timers::callback::Timeout;
use rustmas_webapi_client::GatewayError;
use yew::{Callback, Html, Properties, Reducible, html};

use crate::{i18n::use_t, icons};

const TOAST_MS: u32 = 2400;

#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    /// Confirms an action; disappears by itself.
    Info(String),
    /// Stays until dismissed.
    Error(String),
    /// The backend has stopped an animation: the text says which one and why.
    Stopped(String),
    /// A capture session holds the lights; the text says what was refused.
    Reserved(String),
}

#[derive(Clone, PartialEq)]
pub struct Notifier(Callback<NoticeAction>);

impl Notifier {
    pub fn info(&self, text: impl Into<String>) {
        self.show(Notice::Info(text.into()));
    }

    fn show(&self, notice: Notice) {
        self.0.emit(NoticeAction::Show(notice));
    }

    /// Shows which animation the backend has stopped, until this is dismissed or `None` is given.
    pub fn stopped(&self, text: Option<String>) {
        self.0.emit(NoticeAction::Stopped(text));
    }

    /// Reports what stays until dismissed.
    pub fn error(&self, text: impl Into<String>) {
        self.show(Notice::Error(text.into()));
    }

    /// Reports that something was refused because a capture session holds the lights.
    pub fn reserved(&self, refused: impl Into<String>) {
        self.show(Notice::Reserved(refused.into()));
    }

    /// Reports a failed request: `action` says what was tried ("Couldn't save the parameters").
    pub fn failure(&self, action: &str, error: &GatewayError) {
        log::error!("{action}: {error}");
        if error.is_conflict() {
            self.show(Notice::Reserved(format!("{action}.")));
        } else {
            self.show(Notice::Error(format!("{action}: {error}")));
        }
    }
}

#[yew::hook]
pub fn use_notifier() -> Notifier {
    yew::use_context::<Notifier>().expect("a notifier to be provided")
}

#[derive(Default, PartialEq)]
struct Notices {
    next_id: u32,
    shown: Vec<(u32, Notice)>,
}

enum NoticeAction {
    Show(Notice),
    Dismiss(u32),
    /// The text of [`Notice::Stopped`], or that there is none.
    Stopped(Option<String>),
}

impl Reducible for Notices {
    type Action = NoticeAction;

    fn reduce(self: Rc<Self>, action: Self::Action) -> Rc<Self> {
        let mut shown = self.shown.clone();
        let mut next_id = self.next_id;
        match action {
            NoticeAction::Show(notice) => {
                // One banner about the lights, one toast about the last action.
                shown.retain(|(_, n)| match (&notice, n) {
                    (Notice::Reserved(_), Notice::Reserved(_)) => false,
                    (Notice::Info(_), Notice::Info(_)) => false,
                    (Notice::Error(a), Notice::Error(b)) => a != b,
                    _ => true,
                });
                shown.push((next_id, notice));
                next_id += 1;
            }
            NoticeAction::Stopped(text) => {
                shown.retain(|(_, n)| !matches!(n, Notice::Stopped(_)));
                if let Some(text) = text {
                    shown.push((next_id, Notice::Stopped(text)));
                    next_id += 1;
                }
            }
            NoticeAction::Dismiss(id) => shown.retain(|(i, _)| *i != id),
        }
        Rc::new(Self { next_id, shown })
    }
}

#[derive(Properties, PartialEq)]
pub struct NotificationsProps {
    pub children: Html,
}

/// Provides a [`Notifier`] to its children and shows the notices under the top bar.
#[yew::function_component(Notifications)]
pub fn notifications(props: &NotificationsProps) -> Html {
    let notices = yew::use_reducer(Notices::default);
    let t = use_t();
    let dismiss_label = t.t("dismiss");

    let notifier = yew::use_memo((), {
        let notices = notices.dispatcher();
        move |_| Notifier(Callback::from(move |action| notices.dispatch(action)))
    });

    // Info toasts go away by themselves.
    {
        let dispatcher = notices.dispatcher();
        let latest_info = notices
            .shown
            .iter()
            .rev()
            .find(|(_, n)| matches!(n, Notice::Info(_)))
            .map(|(id, _)| *id);
        yew::use_effect_with(latest_info, move |latest_info| {
            let timeout = latest_info.map(|id| {
                Timeout::new(TOAST_MS, move || {
                    dispatcher.dispatch(NoticeAction::Dismiss(id));
                })
            });
            move || drop(timeout)
        });
    }

    let dismiss = |id: u32| {
        let dispatcher = notices.dispatcher();
        Callback::from(move |_| dispatcher.dispatch(NoticeAction::Dismiss(id)))
    };

    html! {
        <yew::ContextProvider<Notifier> context={(*notifier).clone()}>
            { props.children.clone() }
            <div class="toasts">
                { for notices.shown.iter().map(|(id, notice)| match notice {
                    Notice::Info(text) => html! {
                        <div key={*id} role="status" class="toast window">{ text }</div>
                    },
                    Notice::Error(text) => html! {
                        <div key={*id} role="alert" class="toast error window">
                            <span>{ text }</span>
                            <button type="button" class="btn ico plain"
                                aria-label={dismiss_label.clone()}
                                onclick={dismiss(*id)}>{ icons::close() }</button>
                        </div>
                    },
                    Notice::Stopped(text) => html! {
                        <div key={*id} role="alert" class="toast error window">
                            <span>
                                { text }<br />
                                <span class="detail">{ t.t("stopped-detail") }</span>
                            </span>
                            <button type="button" class="btn ico plain"
                                aria-label={dismiss_label.clone()}
                                onclick={dismiss(*id)}>{ icons::close() }</button>
                        </div>
                    },
                    Notice::Reserved(text) => html! {
                        <div key={*id} role="alert" class="toast reserved window">
                            <span>
                                { t.t("lights-reserved") }<br />
                                <span class="detail">{ text }</span>
                            </span>
                            <button type="button" class="btn ico plain"
                                aria-label={dismiss_label.clone()}
                                onclick={dismiss(*id)}>{ icons::close() }</button>
                        </div>
                    },
                }) }
            </div>
        </yew::ContextProvider<Notifier>>
    }
}
