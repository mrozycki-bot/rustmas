//! Screen 6: the lights of a view one by one, each on the picture taken with only it on, with a
//! ring where it was found: green if the detection is used, red if it was not found or has been
//! rejected. A detection can be rejected here, and a rejection taken back.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use rustmas_configurator_app_bridge::Translator;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use web_sys::{HtmlInputElement, Url};
use webapi_model::capture::{CaptureView, CaptureViewDetections};
use yew::prelude::*;

use crate::{
    app::Screen,
    canvas::{Canvas, picture_url},
    geometry::{Viewport, change_for, step_light},
    review::{change_light, counts},
    tauri, words,
};

/// Radius of the ring, in screen pixels.
const RING: f64 = 16.0;
/// How many lights before and after the shown one are loaded ahead.
const AHEAD: usize = 2;

/// The pictures of the lights near the shown one, as object URLs, for one attempt.
#[derive(Default)]
struct Pictures {
    attempt: u32,
    shown: usize,
    loaded: HashMap<usize, Result<String, String>>,
    loading: HashSet<usize>,
}

impl Pictures {
    fn near(&self, index: usize) -> bool {
        index.abs_diff(self.shown) <= AHEAD
    }

    /// Gives back what is far from the shown light.
    fn forget_far(&mut self) {
        let far: Vec<usize> = self
            .loaded
            .keys()
            .copied()
            .filter(|&index| !self.near(index))
            .collect();
        for index in far {
            if let Some(Ok(url)) = self.loaded.remove(&index) {
                let _ = Url::revoke_object_url(&url);
            }
        }
    }

    fn forget_all(&mut self) {
        for (_, picture) in self.loaded.drain() {
            if let Ok(url) = picture {
                let _ = Url::revoke_object_url(&url);
            }
        }
        self.loading.clear();
    }
}

/// Loads the pictures of the shown light and of those around it which are not loaded yet.
fn load_around(
    pictures: &Rc<RefCell<Pictures>>,
    redraw: &UseForceUpdateHandle,
    id: &str,
    view: CaptureView,
    detections: &CaptureViewDetections,
) {
    let count = detections.detections.len();
    let mut state = pictures.borrow_mut();
    let shown = state.shown;
    let attempt = state.attempt;
    // The shown light first, then the next ones, which are looked at more often than earlier ones.
    let mut wanted = vec![shown];
    for distance in 1..=AHEAD {
        wanted.push(shown + distance);
        if let Some(before) = shown.checked_sub(distance) {
            wanted.push(before);
        }
    }
    for index in wanted {
        let skipped = detections
            .detections
            .get(index)
            .is_none_or(|light| light.skipped);
        if index >= count
            || skipped
            || state.loaded.contains_key(&index)
            || state.loading.contains(&index)
        {
            continue;
        }
        state.loading.insert(index);
        let (pictures, redraw, id) = (pictures.clone(), redraw.clone(), id.to_owned());
        spawn_local(async move {
            let picture = tauri::call_bytes(
                "view_light_picture",
                json!({ "id": id, "view": view, "index": index, "attempt": attempt }),
            )
            .await
            .and_then(|bytes| picture_url(&bytes));
            let mut state = pictures.borrow_mut();
            let wanted = state.attempt == attempt && state.loading.remove(&index);
            if wanted && state.near(index) {
                state.loaded.insert(index, picture);
                drop(state);
                redraw.force_update();
            } else if let Ok(url) = picture {
                let _ = Url::revoke_object_url(&url);
            }
        });
    }
}

#[derive(Properties, PartialEq)]
pub struct LightsProps {
    pub id: String,
    pub view: CaptureView,
    pub on_go: Callback<Screen>,
}

#[function_component(Lights)]
pub fn lights(props: &LightsProps) -> Html {
    let t = use_context::<Translator>().unwrap_or_default();
    let detections = use_state(|| None::<Result<CaptureViewDetections, String>>);
    let index = use_state(|| 0usize);
    let close_up = use_state(|| true);
    let busy = use_state(|| false);
    let notice = use_state(|| None::<String>);
    let pictures = use_mut_ref(Pictures::default);
    let redraw = use_force_update();

    {
        let detections = detections.clone();
        use_effect_with((props.id.clone(), props.view), move |(id, view)| {
            let (id, view) = (id.clone(), *view);
            spawn_local(async move {
                let loaded =
                    tauri::call("view_detections", json!({ "id": id, "view": view })).await;
                detections.set(Some(loaded));
            });
            || ()
        });
    }
    // Every picture is given back when the screen is left.
    {
        let pictures = pictures.clone();
        use_effect_with((), move |()| move || pictures.borrow_mut().forget_all());
    }
    // The pictures of the shown light and of its neighbours, of the attempt the detections are of.
    {
        let (pictures, redraw, id, view) = (
            pictures.clone(),
            redraw.clone(),
            props.id.clone(),
            props.view,
        );
        let attempt = match &*detections {
            Some(Ok(loaded)) => Some(loaded.attempt),
            _ => None,
        };
        let detections = detections.clone();
        use_effect_with((*index, attempt), move |&(index, attempt)| {
            if let (Some(attempt), Some(Ok(loaded))) = (attempt, &*detections) {
                {
                    let mut state = pictures.borrow_mut();
                    if state.attempt != attempt {
                        state.forget_all();
                        state.attempt = attempt;
                    }
                    state.shown = index;
                    state.forget_far();
                }
                load_around(&pictures, &redraw, &id, view, loaded);
            }
            || ()
        });
    }

    let go_to = {
        let (index, detections, notice) = (index.clone(), detections.clone(), notice.clone());
        Callback::from(move |next: usize| {
            if let Some(Ok(loaded)) = &*detections {
                index.set(next.min(loaded.detections.len().saturating_sub(1)));
                notice.set(None);
            }
        })
    };
    let step = |delta: isize| {
        let (go_to, index, detections) = (go_to.clone(), *index, detections.clone());
        Callback::from(move |_: MouseEvent| {
            if let Some(Ok(loaded)) = &*detections {
                go_to.emit(step_light(index, loaded.detections.len(), delta));
            }
        })
    };
    let on_slide = {
        let go_to = go_to.clone();
        Callback::from(move |event: InputEvent| {
            let input: HtmlInputElement = event.target_unchecked_into();
            if let Ok(next) = input.value().parse::<usize>() {
                go_to.emit(next);
            }
        })
    };
    let toggle = {
        let (id, view, detections, busy, notice, t) = (
            props.id.clone(),
            props.view,
            detections.clone(),
            busy.clone(),
            notice.clone(),
            t.clone(),
        );
        let index = *index;
        Callback::from(move |_: MouseEvent| {
            let Some(Ok(loaded)) = &*detections else {
                return;
            };
            let Some(change) = loaded.detections.get(index).and_then(change_for) else {
                return;
            };
            let attempt = loaded.attempt;
            let (id, detections, busy, notice, t) = (
                id.clone(),
                detections.clone(),
                busy.clone(),
                notice.clone(),
                t.clone(),
            );
            busy.set(true);
            spawn_local(async move {
                match change_light(&id, view, attempt, change).await {
                    Ok(Some(changed)) => {
                        detections.set(Some(Ok(changed)));
                        notice.set(None);
                    }
                    Ok(None) => {
                        notice.set(Some(t.t("review-outdated")));
                        let loaded =
                            tauri::call("view_detections", json!({ "id": id, "view": view })).await;
                        detections.set(Some(loaded));
                    }
                    Err(error) => notice.set(Some(error)),
                }
                busy.set(false);
            });
        })
    };
    let back = {
        let (on_go, id, view) = (props.on_go.clone(), props.id.clone(), props.view);
        Callback::from(move |_| {
            on_go.emit(Screen::Review {
                id: id.clone(),
                view,
            })
        })
    };
    let switch_zoom = {
        let close_up = close_up.clone();
        Callback::from(move |_| close_up.set(!*close_up))
    };

    let loaded = match &*detections {
        None => {
            return html! { <div class="review"><p>{ t.t("review-loading") }</p></div> };
        }
        Some(Err(error)) => {
            return html! {
                <div class="review">
                    <div class="toolbar">
                        <button class="secondary" onclick={back}>{ t.t("review-back") }</button>
                    </div>
                    <p class="error">{ error.clone() }</p>
                </div>
            };
        }
        Some(Ok(loaded)) => loaded,
    };
    let count = loaded.detections.len();
    let Some(light) = loaded.detections.get(*index).cloned() else {
        return html! {
            <div class="review">
                <div class="toolbar">
                    <button class="secondary" onclick={back}>{ t.t("review-back") }</button>
                    <span>{ counts(&t, loaded) }</span>
                </div>
            </div>
        };
    };

    let body = if light.skipped {
        html! { <div class="canvas empty"><p>{ words::light_state(&t, &light) }</p></div> }
    } else {
        match pictures.borrow().loaded.get(&light.index) {
            None => html! { <div class="canvas empty"><p>{ t.t("lights-loading") }</p></div> },
            Some(Err(error)) => {
                html! { <div class="canvas empty"><p class="error">{ error.clone() }</p></div> }
            }
            Some(Ok(url)) => {
                let point = (light.x as f64, light.y as f64);
                let used = light.detected && !light.rejected;
                let marks = Callback::from(move |view: Viewport| {
                    let (x, y) = view.to_screen(point);
                    let class = if used { "ring found" } else { "ring missing" };
                    html! {
                        <circle class={class} cx={x.to_string()} cy={y.to_string()} r={RING.to_string()} />
                    }
                });
                html! {
                    <Canvas key={light.index} image_url={url.clone()}
                        width={loaded.width} height={loaded.height} marks={marks}
                        focus={(*close_up).then_some(point)} />
                }
            }
        }
    };
    let action = change_for(&light).map(|change| match change {
        crate::geometry::Change::Reject(_) => t.t("lights-reject"),
        crate::geometry::Change::Restore(_) => t.t("lights-restore"),
    });
    let state_class = if light.skipped {
        "state"
    } else if light.detected && !light.rejected {
        "state ok"
    } else {
        "state bad"
    };

    html! {
        <div class="review lights">
            <div class="toolbar">
                <button class="secondary" onclick={back}>{ t.t("review-back") }</button>
                <strong>{ words::review_view_heading(&t, props.view) }</strong>
                <span>{ counts(&t, loaded) }</span>
                <button class="secondary" onclick={switch_zoom}>
                    { if *close_up { t.t("lights-whole") } else { t.t("lights-close-up") } }
                </button>
            </div>
            <div class="light-info">
                <strong>{ words::light_heading(&t, light.index, count) }</strong>
                <span class={state_class}>{ words::light_state(&t, &light) }</span>
            </div>
            { body }
            <input type="range" class="light-slider" min="0" max={count.saturating_sub(1).to_string()}
                value={index.to_string()} oninput={on_slide} />
            <div class="light-buttons">
                <button class="secondary" onclick={step(-1)} disabled={*index == 0}>
                    { t.t("lights-previous") }
                </button>
                if let Some(action) = action {
                    <button class={if light.rejected { "secondary" } else { "danger" }}
                        onclick={toggle} disabled={*busy}>{ action }</button>
                }
                <button class="secondary" onclick={step(1)} disabled={*index + 1 >= count}>
                    { t.t("lights-next") }
                </button>
            </div>
            <p class="hint">{ t.t("lights-hint") }</p>
            if let Some(message) = &*notice { <p class="error">{ message.clone() }</p> }
        </div>
    }
}
