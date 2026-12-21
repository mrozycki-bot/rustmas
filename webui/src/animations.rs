//! The animations panel: search, filter chips from the plugins' tags, and the list.

use rustmas_webapi_client::Animation;
use web_sys::HtmlInputElement;
use yew::{Callback, Html, Properties, TargetCast, html};

use crate::icons;

/// The chips, with the tags each one matches. `All` matches everything but the test animations.
const FILTERS: [(&str, &[&str]); 6] = [
    ("All", &[]),
    ("Rainbow", &["rainbow"]),
    ("3D", &["3d"]),
    ("Audio & MIDI", &["audio", "midi"]),
    ("Interactive", &["interactive"]),
    ("Testing", &["testing"]),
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

#[derive(Properties, PartialEq)]
pub struct AnimationPanelProps {
    pub animations: Option<Vec<Animation>>,
    pub current: Option<String>,
    pub on_pick: Callback<Animation>,
    /// Extra classes (`shown` on the phone's tab).
    pub class: &'static str,
}

#[yew::function_component(AnimationPanel)]
pub fn animation_panel(props: &AnimationPanelProps) -> Html {
    let query = yew::use_state(String::new);
    let filter = yew::use_state(|| 0usize);

    let oninput = {
        let query = query.clone();
        Callback::from(move |e: yew::InputEvent| {
            query.set(e.target_unchecked_into::<HtmlInputElement>().value())
        })
    };

    let count = props.animations.as_ref().map_or(0, Vec::len);
    let list = match &props.animations {
        None => html! { <p class="note">{ "Loading animations…" }</p> },
        Some(animations) => {
            let rows: Vec<_> = animations
                .iter()
                .filter(|a| shown(a, *filter, &query))
                .collect();
            if rows.is_empty() {
                if query.trim().is_empty() {
                    html! { <p class="note">{ "No animation here." }</p> }
                } else {
                    html! {
                        <p class="note">{ format!("No animation matches “{}”.", query.trim()) }</p>
                    }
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
                                            <span class="tag">{ "test" }</span>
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
        <section class={format!("panel anims glass {}", props.class)} aria-label="Animations">
            <div class="panel-head">
                <h2 class="display-heading desktop-only">{ "Animations" }</h2>
                <label class="search">
                    { icons::search() }
                    <span class="sr-only">{ "Search animations" }</span>
                    <input type="search" placeholder={format!("Search {count} animations")}
                        value={(*query).clone()} {oninput} />
                </label>
                <div class="chips" role="group" aria-label="Filter animations">
                    { for FILTERS.iter().enumerate().map(|(i, (label, _))| {
                        let on = *filter == i;
                        let onclick = {
                            let filter = filter.clone();
                            Callback::from(move |_| filter.set(i))
                        };
                        html! {
                            <button type="button" class={if on { "chip on" } else { "chip" }}
                                aria-pressed={on.to_string()} {onclick}>{ *label }</button>
                        }
                    }) }
                </div>
            </div>
            <div class="scroll">{ list }</div>
        </section>
    }
}
