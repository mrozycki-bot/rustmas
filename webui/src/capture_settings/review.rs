//! A view of a capture: its detections one by one, and the trunk of the tree.

use std::{collections::HashMap, rc::Rc};

use rustmas_capture_review::{Canvas, Mark, Viewport, mark_of, nearest_light};
use rustmas_webapi_client::capture::CaptureClientError;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::KeyboardEvent;
use webapi_model::capture::{
    CaptureKind, CaptureLightDetection, CaptureLightsRequest, CapturePicture, CaptureSessionStatus,
    CaptureTrunkRequest, CaptureView, CaptureViewDetections,
};
use yew::{Callback, Html, Properties, UseReducerHandle, UseStateHandle, html};
use yew_router::prelude::use_navigator;

use super::{
    CaptureApi, Changes, ask, is_active, is_damaged, is_recalculating, texts, trunk::Trunk,
    use_capture_api, use_captures, use_changes,
};
use crate::{
    Route,
    i18n::{Translator, use_t},
    icons,
    scene::is_text_input,
    settings::route_link,
    state::AppState,
};

/// How near to a ring a click has to be, in screen pixels.
const REACH: f64 = 24.0;
/// Radius of a ring, in screen pixels.
const RING: f64 = 9.0;
/// The same for the picture of one light, which is enlarged.
const LARGE_RING: f64 = 26.0;
const CLOSE_UP: f64 = 6.0;

#[derive(Properties, PartialEq)]
pub struct ReviewPageProps {
    pub id: String,
    pub view: CaptureView,
    /// The trunk instead of the detections.
    pub trunk: bool,
    pub state: UseReducerHandle<AppState>,
}

/// What is known about the view on the page.
#[derive(Clone, PartialEq)]
pub struct Loaded {
    view: CaptureView,
    status: CaptureSessionStatus,
    /// Why there is nothing to look at is an error.
    pub detections: Result<CaptureViewDetections, String>,
}

async fn load(
    api: CaptureApi,
    id: String,
    view: CaptureView,
) -> Result<Loaded, CaptureClientError> {
    let status = api.session_status(&id).await?;
    let detections = api.detections(&id, view).await.map_err(|e| match e {
        CaptureClientError::Api { message, .. } => message,
        e => e.to_string(),
    });
    Ok(Loaded {
        view,
        status,
        detections,
    })
}

/// Whether the backend has pictures of a view to look at.
pub fn has_pictures(status: &CaptureSessionStatus, view: CaptureView) -> bool {
    status
        .views
        .iter()
        .find(|status| status.view == view)
        .and_then(|status| status.completed.as_ref())
        .is_some_and(|attempt| attempt.pictures && attempt.problem.is_none())
}

/// Changes something in the view which is on the page.
#[derive(Clone)]
pub struct ViewChanges {
    pub changes: Changes,
    id: String,
    loaded: UseStateHandle<Option<Rc<Loaded>>>,
    reload: Callback<()>,
}

impl ViewChanges {
    /// Sends a change, with the attempt which was looked at. If the view is another one by now, it is
    /// loaded again.
    fn send<F: Future<Output = Result<CaptureViewDetections, CaptureClientError>>>(
        &self,
        action: &'static str,
        request: impl FnOnce(CaptureApi, String, CaptureView, u32) -> F + 'static,
    ) {
        let Some(old) = (*self.loaded).clone() else {
            return;
        };
        let Ok(attempt) = old.detections.as_ref().map(|detections| detections.attempt) else {
            return;
        };
        if *self.changes.busy {
            return;
        }
        self.changes.busy.set(true);
        let this = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let changes = &this.changes;
            match request(changes.api.clone(), this.id.clone(), old.view, attempt).await {
                Ok(detections) => this.loaded.set(Some(Rc::new(Loaded {
                    detections: Ok(detections),
                    ..(*old).clone()
                }))),
                Err(CaptureClientError::Api { status: 409, .. }) => {
                    changes.notify.error(changes.t.t("review-outdated"));
                    this.reload.emit(());
                }
                Err(e) => changes.failed(action, &e),
            }
            changes.busy.set(false);
        });
    }

    fn judge(&self, light: usize, accept: bool) {
        self.send("error-capture-save", async move |api, id, view, attempt| {
            let request = CaptureLightsRequest {
                lights: vec![light],
                attempt: Some(attempt),
            };
            match accept {
                true => api.restore_lights(&id, view, &request).await,
                false => api.reject_lights(&id, view, &request).await,
            }
        });
    }

    pub fn mark_trunk(&self, trunk: Option<webapi_model::capture::CapturePoint>) {
        self.send("error-capture-save", async move |api, id, view, attempt| {
            let request = CaptureTrunkRequest {
                trunk,
                attempt: Some(attempt),
            };
            api.mark_trunk(&id, view, &request).await
        });
    }
}

#[yew::function_component(ReviewPage)]
pub fn review_page(props: &ReviewPageProps) -> Html {
    let t = use_t();
    let api = use_capture_api();
    let navigator = use_navigator().expect("a router");
    let captures = use_captures(props.state.captures, props.state.live);
    let changes = use_changes(Callback::noop());
    let loaded = yew::use_state(|| None::<Rc<Loaded>>);
    let problem = yew::use_state(|| None::<String>);
    let reloads = yew::use_state(|| 0u32);

    let summary = captures.find(&props.id).cloned();
    // Never for one which holds the lights: see the module.
    let looked_at = summary
        .as_ref()
        .filter(|summary| !is_active(summary) && !is_damaged(summary))
        .map(is_recalculating);
    yew::use_effect_with((looked_at, props.view, props.state.captures, *reloads), {
        let (loaded, problem, id) = (loaded.clone(), problem.clone(), props.id.clone());
        move |&(looked_at, view, ..)| {
            let cancel = looked_at.map(|_| {
                ask(load(api, id, view), move |answer| match answer {
                    Ok(answer) => {
                        problem.set(None);
                        loaded.set(Some(Rc::new(answer)));
                    }
                    Err(e) => problem.set(Some(e.to_string())),
                })
            });
            move || {
                if let Some(cancel) = cancel {
                    cancel();
                }
            }
        }
    });

    let view_changes = ViewChanges {
        changes,
        id: props.id.clone(),
        loaded: loaded.clone(),
        reload: Callback::from(move |()| reloads.set(*reloads + 1)),
    };

    let back = {
        let to = Route::Capture {
            id: props.id.clone(),
        };
        route_link(
            &navigator,
            to,
            "btn ico plain",
            false,
            html! {
                <>{ icons::chevron_left() }<span class="sr-only">{ t.t("review-back") }</span></>
            },
        )
    };
    let view_name = t.t(match props.view {
        CaptureView::Front => "review-view-front",
        CaptureView::Right => "review-view-right",
        CaptureView::Back => "review-view-back",
        CaptureView::Left => "review-view-left",
    });
    let title = match &summary {
        Some(summary) => format!("{}: {view_name}", texts::title(&t, summary)),
        None => view_name,
    };
    let page = |content: Html| {
        html! {
            <>
                <div class="back-row">{ back.clone() }<h3>{ title.clone() }</h3></div>
                { content }
            </>
        }
    };
    let note = |text: String| page(html! { <p class="note" role="status">{ text }</p> });

    let Some(summary) = &summary else {
        return note(match (&captures.list, &captures.problem) {
            (Some(_), _) => t.t("capture-unknown"),
            (None, Some(problem)) => format!("{}: {problem}", t.t("error-captures-load")),
            (None, None) => t.t("loading"),
        });
    };
    if is_active(summary) {
        return note(t.t("capture-active-hint"));
    }
    if let Some(problem) = &summary.problem {
        return note(problem.clone());
    }
    // What is there while the next view is loading.
    let Some(known) = &*loaded else {
        return note(match &*problem {
            Some(problem) => format!("{}: {problem}", t.t("error-capture-load")),
            None => t.t("loading"),
        });
    };

    let views = known.status.kind.views();
    let has_trunk = known.status.kind == CaptureKind::ThreeD;
    let trunk = props.trunk && has_trunk;
    let link = |view: CaptureView, trunk: bool, current: bool, text: String| {
        let class = if current { "item sel" } else { "item" };
        if !has_pictures(&known.status, view) {
            return html! { <button type="button" {class} disabled=true>{ text }</button> };
        }
        let route = Route::view(&props.id, view, trunk);
        route_link(&navigator, route, class, current, html! { { text } })
    };
    let tabs = has_trunk.then(|| {
        html! {
            <div class="review-tabs">
                <nav class="segmented" aria-label={t.t("capture-views")}>
                    { for views.iter().map(|&view| {
                        link(view, trunk, view == props.view, texts::view(&t, view))
                    }) }
                </nav>
                <nav class="segmented" aria-label={t.t("review-what")}>
                    { link(props.view, false, !trunk, t.t("review-detections")) }
                    { link(props.view, true, trunk, t.t("review-trunk")) }
                </nav>
            </div>
        }
    });

    let content = if known.view != props.view {
        html! { <p class="note" role="status">{ t.t("loading") }</p> }
    } else if !has_pictures(&known.status, props.view) {
        html! { <p class="note">{ t.t("review-no-pictures") }</p> }
    } else {
        match &known.detections {
            Err(problem) => html! { <p class="note" role="alert">{ problem }</p> },
            Ok(detections) => {
                let blocked = if summary.archived {
                    Some(t.t("capture-storage-archived"))
                } else if is_recalculating(summary) {
                    Some(t.t("review-recalculating"))
                } else {
                    None
                };
                // Starts anew for every view.
                let key = props.view.name();
                let detections = detections.clone();
                html! {
                    <>
                        if let Some(blocked) = &blocked {
                            <p class="note tight">{ blocked }</p>
                        }
                        if trunk {
                            <Trunk {key} id={props.id.clone()} view={props.view} {detections}
                                changes={view_changes} editable={blocked.is_none()} />
                        } else {
                            <Detections {key} id={props.id.clone()} view={props.view} {detections}
                                changes={view_changes} editable={blocked.is_none()} />
                        }
                    </>
                }
            }
        }
    };
    page(html! { <>{ tabs }{ content }</> })
}

/// Of both [`Detections`] and [`Trunk`].
#[derive(Properties, Clone)]
pub struct ViewProps {
    pub id: String,
    pub view: CaptureView,
    pub detections: CaptureViewDetections,
    pub changes: ViewChanges,
    pub editable: bool,
}

impl PartialEq for ViewProps {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.view == other.view
            && self.detections == other.detections
            && self.editable == other.editable
            && *self.changes.changes.busy == *other.changes.changes.busy
            && self.changes.changes.t == other.changes.changes.t
    }
}

/// How large the page is: a picture is fitted into its place once, and anew for another width.
#[yew::hook]
pub fn use_page_width() -> i32 {
    let width = || {
        web_sys::window()
            .and_then(|window| window.inner_width().ok()?.as_f64())
            .unwrap_or_default() as i32
    };
    let state = yew::use_state(width);
    yew::use_effect_with((), {
        let state = state.setter();
        move |()| {
            let listener = on_window::<web_sys::Event>("resize", move |_| state.set(width()));
            move || drop(listener)
        }
    });
    *state
}

/// Listens until dropped, before anything else does.
struct Listener(&'static str, Box<dyn AsRef<wasm_bindgen::JsValue>>);

fn on_window<E: wasm_bindgen::convert::FromWasmAbi + 'static>(
    event: &'static str,
    heard: impl Fn(E) + 'static,
) -> Listener {
    let closure = Closure::<dyn Fn(E)>::new(heard);
    if let Some(window) = web_sys::window() {
        let _ = window.add_event_listener_with_callback_and_bool(
            event,
            closure.as_ref().unchecked_ref(),
            true,
        );
    }
    Listener(event, Box::new(closure))
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            let callback = (*self.1).as_ref().unchecked_ref();
            let _ = window.remove_event_listener_with_callback_and_bool(self.0, callback, true);
        }
    }
}

/// The place of a picture, as wide as there is room for, but not higher than fits on the screen.
pub fn picture_style(detections: &CaptureViewDetections) -> String {
    format!(
        "aspect-ratio: {} / {}",
        detections.width.max(1),
        detections.height.max(1)
    )
}

/// Which lights are gone through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Filter {
    All,
    ToCheck,
    NotFound,
    Rejected,
}

impl Filter {
    const EVERY: [Self; 4] = [Self::All, Self::ToCheck, Self::NotFound, Self::Rejected];

    fn wants(self, light: &CaptureLightDetection) -> bool {
        match self {
            Filter::All => true,
            Filter::ToCheck => light.to_check,
            Filter::NotFound => mark_of(light) == Some(Mark::NotFound),
            Filter::Rejected => light.rejected,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Filter::All => "review-all",
            Filter::ToCheck => "review-to-check",
            Filter::NotFound => "review-not-found",
            Filter::Rejected => "review-rejected",
        }
    }
}

/// The next light of those `wanted` after `from`, or the one before it.
fn step(
    lights: &[CaptureLightDetection],
    from: Option<usize>,
    forward: bool,
    wanted: impl Fn(&CaptureLightDetection) -> bool,
) -> Option<usize> {
    let mut lights = lights.iter().filter(|light| wanted(light));
    let light = match (from, forward) {
        (None, true) => lights.next(),
        (None, false) => lights.next_back(),
        (Some(from), true) => lights.find(|light| light.index > from),
        (Some(from), false) => lights.rfind(|light| light.index < from),
    };
    light.map(|light| light.index)
}

/// Where a light is on the picture: the middle of its pixel. A light of which nothing at all was seen
/// has no place, and is stored in the corner.
fn place(light: &CaptureLightDetection) -> Option<(f64, f64)> {
    let nowhere = !light.detected && light.x == 0 && light.y == 0;
    (!light.skipped && !nowhere).then_some((light.x as f64 + 0.5, light.y as f64 + 0.5))
}

fn can_reject(light: &CaptureLightDetection) -> bool {
    mark_of(light) == Some(Mark::Found)
}

/// Accepting takes a rejection back, or says that a light to check is right.
fn can_accept(light: &CaptureLightDetection) -> bool {
    light.rejected || (light.to_check && can_reject(light))
}

fn describe(t: &Translator, light: &CaptureLightDetection) -> String {
    let confidence = [("confidence", ((light.confidence * 100.0).round()).into())];
    match mark_of(light) {
        None => t.t("review-light-skipped"),
        Some(Mark::NotFound) => t.t("review-light-not-found"),
        Some(Mark::Rejected) => t.t_args("review-light-rejected", &confidence),
        Some(Mark::Found) if light.to_check => t.t_args("review-light-to-check", &confidence),
        Some(Mark::Found) => t.t_args("review-light-found", &confidence),
    }
}

fn ring(light: &CaptureLightDetection, view: Viewport, radius: f64, chosen: bool) -> Html {
    let (Some(mark), Some(place)) = (mark_of(light), place(light)) else {
        return html! {};
    };
    let (x, y) = view.to_screen(place);
    let class = match mark {
        Mark::Found if light.to_check => "ring to-check",
        Mark::Found => "ring found",
        Mark::NotFound => "ring missing",
        Mark::Rejected => "ring rejected",
    };
    let circle = |class: &'static str, r: f64| {
        html! { <circle {class} cx={x.to_string()} cy={y.to_string()} r={r.to_string()} /> }
    };
    let r = radius * 0.8;
    html! {
        <g key={light.index}>
            { circle(class, radius) }
            if mark == Mark::Rejected {
                <path class="ring rejected cross" d={format!(
                    "M{} {}L{} {}M{} {}L{} {}", x - r, y - r, x + r, y + r, x - r, y + r, x + r, y - r
                )} />
            }
            if light.to_check { { circle(class, radius + 4.0) } }
            if chosen { { circle("ring chosen", radius + 8.0) } }
        </g>
    }
}

#[yew::function_component(Detections)]
fn detections(props: &ViewProps) -> Html {
    let t = use_t();
    let api = use_capture_api();
    let width = use_page_width();
    let lights = Rc::new(props.detections.detections.clone());
    let filter = yew::use_state(|| match lights.iter().any(|light| light.to_check) {
        true => Filter::ToCheck,
        false => Filter::All,
    });
    let chosen = yew::use_state(|| match *filter {
        Filter::All => None,
        filter => step(&lights, None, true, |light| filter.wants(light)),
    });
    let light = chosen.and_then(|index| lights.get(index)).cloned();
    let busy = *props.changes.changes.busy;

    let go = |forward: bool| step(&lights, *chosen, forward, |light| filter.wants(light));
    let (previous, next) = (go(false), go(true));
    let judge = |accept: bool| -> Option<Callback<()>> {
        let light = light.as_ref()?;
        let possible = if accept {
            can_accept(light)
        } else {
            can_reject(light)
        };
        if !possible || !props.editable || busy {
            return None;
        }
        let (changes, index) = (props.changes.clone(), light.index);
        Some(Callback::from(move |()| changes.judge(index, accept)))
    };
    let (reject, accept) = (judge(false), judge(true));

    // Anew with every render, so that the keys do what the buttons do.
    yew::use_effect({
        let (chosen, reject, accept) = (chosen.clone(), reject.clone(), accept.clone());
        move || {
            let listener = on_window("keydown", move |e: KeyboardEvent| {
                if is_text_input(e.target()) || e.ctrl_key() || e.meta_key() || e.alt_key() {
                    return;
                }
                let judged = match e.key().as_str() {
                    "ArrowLeft" if previous.is_some() => return chosen.set(previous),
                    "ArrowRight" if next.is_some() => return chosen.set(next),
                    "r" | "R" => &reject,
                    "a" | "A" => &accept,
                    _ => return,
                };
                // R turns the scene otherwise.
                e.prevent_default();
                if let Some(judged) = judged.as_ref().filter(|_| !e.repeat()) {
                    judged.emit(());
                }
            });
            move || drop(listener)
        }
    });

    let mut counts: HashMap<Filter, usize> = HashMap::new();
    for filter in Filter::EVERY {
        counts.insert(filter, lights.iter().filter(|l| filter.wants(l)).count());
    }
    let filters = Filter::EVERY.into_iter().map(|this| {
        let onclick = {
            let (filter, chosen, lights) = (filter.clone(), chosen.clone(), lights.clone());
            Callback::from(move |_| {
                filter.set(this);
                let stays =
                    chosen.is_some_and(|index| lights.get(index).is_some_and(|l| this.wants(l)));
                if !stays && this != Filter::All {
                    chosen.set(step(&lights, None, true, |light| this.wants(light)));
                }
            })
        };
        let on = *filter == this;
        html! {
            <button type="button" class={if on { "btn on" } else { "btn" }}
                aria-pressed={on.to_string()} disabled={counts[&this] == 0 && !on} {onclick}>
                { t.t_args(this.label(), &[("count", counts[&this].into())]) }
            </button>
        }
    });

    let marks = {
        let (lights, filter, chosen) = (lights.clone(), *filter, *chosen);
        Callback::from(move |view: Viewport| {
            let shown = |light: &&CaptureLightDetection| filter.wants(light);
            // The chosen one is on top.
            let rings = lights
                .iter()
                .filter(shown)
                .filter(|light| Some(light.index) != chosen)
                .map(|light| ring(light, view, RING, false));
            let chosen = chosen.and_then(|index| lights.get(index));
            html! {
                <>
                    { for rings }
                    { for chosen.map(|light| ring(light, view, RING, true)) }
                </>
            }
        })
    };
    let on_tap = {
        let (lights, filter, chosen) = (lights.clone(), *filter, chosen.clone());
        Callback::from(move |(view, point): (Viewport, (f64, f64))| {
            let hit = nearest_light(
                &lights,
                view.to_picture(point),
                REACH / view.scale,
                |light| filter.wants(light) && place(light).is_some(),
            );
            if let Some(light) = hit {
                chosen.set(Some(light.index));
            }
        })
    };
    let attempt = Some(props.detections.attempt);
    let reference = api
        .reference_raw_url(&props.id, props.view, attempt)
        .unwrap_or_default();

    let close_up = light.as_ref().filter(|light| !light.skipped).map(|light| {
        let url = api
            .light_picture_url(
                &props.id,
                props.view,
                light.index,
                CapturePicture::On,
                attempt,
            )
            .unwrap_or_default();
        let marks = {
            let light = light.clone();
            Callback::from(move |view: Viewport| ring(&light, view, LARGE_RING, false))
        };
        html! {
            <div class="picture close-up">
                <Canvas key={format!("{}-{width}", light.index)} image_url={url} {marks}
                    width={props.detections.width} height={props.detections.height}
                    focus={place(light)} focus_zoom={CLOSE_UP} button_class="btn ico"
                    zoom_out_label={t.t("zoom-out")} zoom_in_label={t.t("zoom-in")} />
            </div>
        }
    });
    let press = |judged: &Option<Callback<()>>| {
        judged
            .as_ref()
            .map(|judged| judged.reform(|_: web_sys::MouseEvent| ()))
    };
    let go_to = |index: Option<usize>| {
        let chosen = chosen.clone();
        Callback::from(move |_: web_sys::MouseEvent| chosen.set(index))
    };

    html! {
        <div class="review">
            <div class="picture" style={picture_style(&props.detections)}>
                <Canvas key={width} image_url={reference} {marks} {on_tap} button_class="btn ico"
                    width={props.detections.width} height={props.detections.height}
                    zoom_out_label={t.t("zoom-out")} zoom_in_label={t.t("zoom-in")} />
            </div>
            <div class="review-side">
                <div class="filters" role="group" aria-label={t.t("review-filter")}>
                    { for filters }
                </div>
                { close_up }
                <div aria-live="polite">
                    if let Some(light) = &light {
                        <strong>{ t.t_args("review-light", &[("index", light.index.into())]) }</strong>
                        <div class="control-desc">{ describe(&t, light) }</div>
                    } else {
                        <span class="control-desc">{ t.t("review-choose") }</span>
                    }
                </div>
                <div class="pair">
                    <button type="button" class="btn danger" disabled={reject.is_none()}
                        aria-keyshortcuts="R" onclick={press(&reject)}>{ t.t("review-reject") }</button>
                    <button type="button" class="btn gold" disabled={accept.is_none()}
                        aria-keyshortcuts="A" onclick={press(&accept)}>{ t.t("review-accept") }</button>
                    <button type="button" class="btn" disabled={previous.is_none()}
                        onclick={go_to(previous)}>{ t.t("review-previous") }</button>
                    <button type="button" class="btn" disabled={next.is_none()}
                        onclick={go_to(next)}>{ t.t("review-next") }</button>
                </div>
                <p class="control-desc keys">{ t.t("review-keys") }</p>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(index: usize) -> CaptureLightDetection {
        CaptureLightDetection {
            index,
            x: 10,
            y: 20,
            confidence: 0.9,
            detected: true,
            skipped: false,
            rejected: false,
            to_check: false,
        }
    }

    #[test]
    fn going_through_a_filter_skips_the_others_and_stops_at_the_ends() {
        let mut lights: Vec<_> = (0..5).map(light).collect();
        lights[1].rejected = true;
        lights[3].rejected = true;
        let go = |from, forward| step(&lights, from, forward, |l| Filter::Rejected.wants(l));

        assert_eq!(go(None, true), Some(1));
        assert_eq!(go(None, false), Some(3));
        assert_eq!(go(Some(1), true), Some(3));
        assert_eq!(go(Some(3), true), None);
        assert_eq!(go(Some(1), false), None);
        // From a light which the filter doesn't show (any more).
        assert_eq!(go(Some(2), true), Some(3));
        assert_eq!(go(Some(2), false), Some(1));
    }

    #[test]
    fn only_what_changes_something_is_offered() {
        let found = light(0);
        assert!(can_reject(&found) && !can_accept(&found));
        let to_check = CaptureLightDetection {
            to_check: true,
            ..light(0)
        };
        assert!(can_reject(&to_check) && can_accept(&to_check));
        let rejected = CaptureLightDetection {
            rejected: true,
            ..light(0)
        };
        assert!(!can_reject(&rejected) && can_accept(&rejected));
        let missing = CaptureLightDetection {
            detected: false,
            ..light(0)
        };
        assert!(!can_reject(&missing) && !can_accept(&missing));
    }

    #[test]
    fn a_light_which_was_not_seen_has_no_place() {
        assert_eq!(place(&light(0)), Some((10.5, 20.5)));
        let mut missing = light(0);
        missing.detected = false;
        assert_eq!(place(&missing), Some((10.5, 20.5)));
        (missing.x, missing.y) = (0, 0);
        assert_eq!(place(&missing), None);
    }
}
