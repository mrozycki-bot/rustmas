//! The animations panel: search, filter chips from the plugins' tags, and the list.

use rustmas_webapi_client::Animation;
use web_sys::HtmlInputElement;
use yew::{Callback, Html, Properties, TargetCast, html};

use crate::{
    i18n::{Translator, use_t},
    icons,
};

/// The chips (their messages), with the tags each one matches. `All` matches everything but the
/// test animations.
const FILTERS: [(&str, &[&str]); 6] = [
    ("filter-all", &[]),
    ("filter-rainbow", &["rainbow"]),
    ("filter-3d", &["3d"]),
    ("filter-audio-midi", &["audio", "midi"]),
    ("filter-interactive", &["interactive"]),
    ("filter-testing", &["testing"]),
];

fn is_test(animation: &Animation) -> bool {
    animation.tags.iter().any(|t| t == "testing")
}

/// Whether `animation` is listed under the chip `filter` (an index into `FILTERS`) for `query`.
fn shown(animation: &Animation, filter: usize, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    let matches_query = query.is_empty() || animation.name.to_lowercase().contains(&query);
    let tags = FILTERS[filter].1;
    let matches_filter = if tags.is_empty() {
        // "All" hides the test animations unless the search asks for them.
        !is_test(animation) || !query.is_empty()
    } else {
        animation.tags.iter().any(|t| tags.contains(&t.as_str()))
    };
    matches_query && matches_filter
}

/// Whether `animation` is in a list with a search but no filters.
pub fn found(animation: &Animation, query: &str) -> bool {
    shown(animation, 0, query)
}

/// The search field above a list of `count` animations.
pub fn search(
    t: &Translator,
    count: usize,
    query: &str,
    oninput: Callback<yew::InputEvent>,
) -> Html {
    html! {
        <label class="search">
            { icons::search() }
            <span class="sr-only">{ t.t("animations-search") }</span>
            <input type="search"
                placeholder={t.t_args("animations-search-placeholder", &[("count", count.into())])}
                value={query.to_owned()} {oninput} />
        </label>
    }
}

#[derive(Properties, PartialEq)]
pub struct AnimationPanelProps {
    pub animations: Option<Vec<Animation>>,
    pub current: Option<String>,
    pub on_pick: Callback<Animation>,
    /// The tabs on top of the window.
    pub tabs: Html,
    /// Extra classes (`shown` on the phone's tab, `behind` another window on a desktop).
    pub class: String,
}

#[yew::function_component(AnimationPanel)]
pub fn animation_panel(props: &AnimationPanelProps) -> Html {
    let query = yew::use_state(String::new);
    let filter = yew::use_state(|| 0usize);
    let t = use_t();

    let oninput = {
        let query = query.clone();
        Callback::from(move |e: yew::InputEvent| {
            query.set(e.target_unchecked_into::<HtmlInputElement>().value())
        })
    };

    let count = props.animations.as_ref().map_or(0, Vec::len);
    let list = match &props.animations {
        None => html! { <p class="note">{ t.t("animations-loading") }</p> },
        Some(animations) => {
            let rows: Vec<_> = animations
                .iter()
                .filter(|a| shown(a, *filter, &query))
                .collect();
            if rows.is_empty() {
                if query.trim().is_empty() {
                    html! { <p class="note">{ t.t("animations-none") }</p> }
                } else {
                    let text = t.t_args("animations-no-match", &[("query", query.trim().into())]);
                    html! { <p class="note">{ text }</p> }
                }
            } else {
                html! {
                    <ul class="anim-list" role="list">
                        { for rows.into_iter().map(|animation| {
                            let on = props.current.as_deref() == Some(animation.id.as_str());
                            let onclick = {
                                let on_pick = props.on_pick.clone();
                                let animation = animation.clone();
                                Callback::from(move |_| on_pick.emit(animation.clone()))
                            };
                            html! {
                                <li key={animation.id.clone()}>
                                    <button type="button" class={if on { "item sel" } else { "item" }}
                                        aria-current={on.then_some("true")} {onclick}>
                                        <span class={if on { "dot on" } else { "dot" }} aria-hidden="true"></span>
                                        <span class="name">{ &animation.name }</span>
                                        if is_test(animation) {
                                            <span class="tag">{ t.t("animations-test-tag") }</span>
                                        }
                                    </button>
                                </li>
                            }
                        }) }
                    </ul>
                }
            }
        }
    };

    html! {
        <section class={format!("panel anims window {}", props.class)}
            aria-label={t.t("tab-animations")}>
            { props.tabs.clone() }
            <div class="panel-head">
                { search(&t, count, &query, oninput) }
                <div class="chips" role="group" aria-label={t.t("animations-filter")}>
                    { for FILTERS.iter().enumerate().map(|(i, (label, _))| {
                        let on = *filter == i;
                        let onclick = {
                            let filter = filter.clone();
                            Callback::from(move |_| filter.set(i))
                        };
                        html! {
                            <button type="button" class={if on { "chip on" } else { "chip" }}
                                aria-pressed={on.to_string()} {onclick}>{ t.t(label) }</button>
                        }
                    }) }
                </div>
            </div>
            <div class="scroll">{ list }</div>
        </section>
    }
}
