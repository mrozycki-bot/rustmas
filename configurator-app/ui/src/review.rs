//! Screen 5: the reference picture of a view with a ring for every light, to reject wrong
//! detections (a reflection, something which moved) and to take a rejection back.

use js_sys::{Array, Uint8Array};
use rustmas_configurator_app_bridge::Lang;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Blob, BlobPropertyBag, Element, PointerEvent, Url, WheelEvent};
use webapi_model::capture::{CaptureView, CaptureViewDetections};
use yew::prelude::*;

use crate::{
    app::Screen,
    geometry::{Change, Mark, Viewport, change_for, light_at, mark_of},
    tauri, words,
};

/// How near to a ring a tap has to be, in screen pixels.
const TAP_RADIUS: f64 = 28.0;
/// How far a finger moves before it is a pan and not a tap, in screen pixels.
const PAN_THRESHOLD: f64 = 8.0;
/// Radius of a ring, in screen pixels.
const RING: f64 = 11.0;

#[derive(Clone, PartialEq)]
struct Loaded {
    detections: CaptureViewDetections,
    image_url: String,
}

async fn load(id: String, view: CaptureView) -> Result<Loaded, String> {
    let detections: CaptureViewDetections =
        tauri::call("view_detections", json!({ "id": id, "view": view })).await?;
    let bytes = tauri::call_bytes("view_reference_raw", json!({ "id": id, "view": view })).await?;
    let mime = if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else {
        "image/png"
    };
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    let parts = Array::of1(&Uint8Array::from(bytes.as_slice()));
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|e| format!("{e:?}"))?;
    let image_url = Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))?;
    Ok(Loaded {
        detections,
        image_url,
    })
}

#[derive(Default)]
struct Gesture {
    /// Pointer ID, position.
    pointers: Vec<(i32, (f64, f64))>,
    start: (f64, f64),
    moved: bool,
}

#[derive(Properties, PartialEq)]
pub struct ReviewProps {
    pub id: String,
    pub view: CaptureView,
    pub on_go: Callback<Screen>,
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[function_component(Review)]
pub fn review(props: &ReviewProps) -> Html {
    let lang = use_context::<Lang>().unwrap_or_default();
    let data = use_state(|| None::<Result<Loaded, String>>);
    let viewport = use_mut_ref(|| Viewport {
        scale: 1.0,
        x: 0.0,
        y: 0.0,
    });
    let whole = use_mut_ref(|| Viewport {
        scale: 1.0,
        x: 0.0,
        y: 0.0,
    });
    let gesture = use_mut_ref(Gesture::default);
    let redraw = use_force_update();
    let container = use_node_ref();
    let notice = use_state(|| None::<String>);

    {
        let data = data.clone();
        use_effect_with((props.id.clone(), props.view), move |(id, view)| {
            let (id, view) = (id.clone(), *view);
            spawn_local(async move { data.set(Some(load(id, view).await)) });
            || ()
        });
    }

    // Fits the picture into the area once it is shown, and whenever the area changes.
    let fit = {
        let (container, viewport, whole, redraw, data) = (
            container.clone(),
            viewport.clone(),
            whole.clone(),
            redraw.clone(),
            data.clone(),
        );
        Callback::from(move |()| {
            let Some(Ok(loaded)) = &*data else { return };
            let Some(element) = container.cast::<Element>() else {
                return;
            };
            let rect = element.get_bounding_client_rect();
            let fitted = Viewport::fit(
                (rect.width(), rect.height()),
                (
                    f64::from(loaded.detections.width),
                    f64::from(loaded.detections.height),
                ),
            );
            *whole.borrow_mut() = fitted;
            *viewport.borrow_mut() = fitted;
            redraw.force_update();
        })
    };

    // Rejecting or restoring, with the attempt which was looked at.
    let change = {
        let (id, view) = (props.id.clone(), props.view);
        let (data, notice) = (data.clone(), notice.clone());
        let fit = fit.clone();
        Callback::from(move |change: Change| {
            let Some(Ok(loaded)) = &*data else { return };
            let attempt = loaded.detections.attempt;
            let (command, index) = match change {
                Change::Reject(index) => ("view_reject", index),
                Change::Restore(index) => ("view_restore", index),
            };
            let (id, data, notice, fit) = (id.clone(), data.clone(), notice.clone(), fit.clone());
            spawn_local(async move {
                let result = tauri::call::<CaptureViewDetections>(
                    command,
                    json!({ "id": id, "view": view, "lights": [index], "attempt": attempt }),
                )
                .await;
                match result {
                    Ok(detections) => {
                        if let Some(Ok(old)) = &*data {
                            data.set(Some(Ok(Loaded {
                                detections,
                                image_url: old.image_url.clone(),
                            })));
                        }
                        notice.set(None);
                    }
                    Err(error) if error.contains("HTTP 409") => {
                        // The view has been redone meanwhile: what was looked at is outdated.
                        notice.set(Some(
                            match lang {
                                Lang::En => "The view has been captured again meanwhile; the new detections are shown",
                                Lang::Pl => "W międzyczasie ten widok został nagrany ponownie; wyświetlono nowe wykrycia",
                            }
                            .to_owned(),
                        ));
                        let loaded = load(id, view).await;
                        data.set(Some(loaded));
                        fit.emit(());
                    }
                    Err(error) => notice.set(Some(error)),
                }
            });
        })
    };

    let point_of = {
        let container = container.clone();
        move |event: &PointerEvent| -> (f64, f64) {
            let rect = container
                .cast::<Element>()
                .map(|element| element.get_bounding_client_rect());
            let (left, top) = rect.map_or((0.0, 0.0), |r| (r.left(), r.top()));
            (
                f64::from(event.client_x()) - left,
                f64::from(event.client_y()) - top,
            )
        }
    };

    let on_down = {
        let (gesture, point_of, container) = (gesture.clone(), point_of.clone(), container.clone());
        Callback::from(move |event: PointerEvent| {
            let point = point_of(&event);
            let mut gesture = gesture.borrow_mut();
            gesture.pointers.push((event.pointer_id(), point));
            if gesture.pointers.len() == 1 {
                gesture.start = point;
                gesture.moved = false;
            } else {
                gesture.moved = true;
            }
            if let Some(element) = container.cast::<Element>() {
                let _ = element.set_pointer_capture(event.pointer_id());
            }
        })
    };
    let on_move = {
        let (gesture, point_of, viewport, whole, redraw) = (
            gesture.clone(),
            point_of.clone(),
            viewport.clone(),
            whole.clone(),
            redraw.clone(),
        );
        Callback::from(move |event: PointerEvent| {
            let point = point_of(&event);
            let mut gesture = gesture.borrow_mut();
            let Some(index) = gesture
                .pointers
                .iter()
                .position(|(id, _)| *id == event.pointer_id())
            else {
                return;
            };
            let before = gesture.pointers.clone();
            gesture.pointers[index].1 = point;
            let mut view = viewport.borrow_mut();
            if gesture.pointers.len() >= 2 {
                let (a, b) = (gesture.pointers[0].1, gesture.pointers[1].1);
                let (old_a, old_b) = (before[0].1, before[1].1);
                let old = distance(old_a, old_b).max(1.0);
                let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let old_middle = ((old_a.0 + old_b.0) / 2.0, (old_a.1 + old_b.1) / 2.0);
                *view = view
                    .pan(middle.0 - old_middle.0, middle.1 - old_middle.1)
                    .zoom(distance(a, b) / old, middle, *whole.borrow());
            } else {
                if !gesture.moved && distance(point, gesture.start) > PAN_THRESHOLD {
                    gesture.moved = true;
                }
                if gesture.moved {
                    let old = before[index].1;
                    *view = view.pan(point.0 - old.0, point.1 - old.1);
                }
            }
            drop(view);
            drop(gesture);
            redraw.force_update();
        })
    };
    let on_up = {
        let (gesture, point_of, viewport, data, change) = (
            gesture.clone(),
            point_of.clone(),
            viewport.clone(),
            data.clone(),
            change.clone(),
        );
        Callback::from(move |event: PointerEvent| {
            let point = point_of(&event);
            let mut gesture = gesture.borrow_mut();
            let was_tap = gesture.pointers.len() == 1 && !gesture.moved;
            gesture.pointers.retain(|(id, _)| *id != event.pointer_id());
            if !was_tap || event.type_() == "pointercancel" {
                return;
            }
            let Some(Ok(loaded)) = &*data else { return };
            let view = *viewport.borrow();
            let tap = view.to_picture(point);
            let radius = TAP_RADIUS / view.scale;
            if let Some(light) = light_at(&loaded.detections.detections, tap, radius)
                && let Some(action) = change_for(light)
            {
                change.emit(action);
            }
        })
    };
    let on_wheel = {
        let (viewport, whole, redraw, container) = (
            viewport.clone(),
            whole.clone(),
            redraw.clone(),
            container.clone(),
        );
        Callback::from(move |event: WheelEvent| {
            event.prevent_default();
            let rect = container
                .cast::<Element>()
                .map(|element| element.get_bounding_client_rect());
            let (left, top) = rect.map_or((0.0, 0.0), |r| (r.left(), r.top()));
            let around = (
                f64::from(event.client_x()) - left,
                f64::from(event.client_y()) - top,
            );
            let factor = if event.delta_y() < 0.0 { 1.25 } else { 0.8 };
            let mut view = viewport.borrow_mut();
            *view = view.zoom(factor, around, *whole.borrow());
            drop(view);
            redraw.force_update();
        })
    };
    let zoom_button = |factor: f64| {
        let (viewport, whole, redraw, container) = (
            viewport.clone(),
            whole.clone(),
            redraw.clone(),
            container.clone(),
        );
        Callback::from(move |_| {
            let rect = container
                .cast::<Element>()
                .map(|element| element.get_bounding_client_rect());
            let middle = rect.map_or((0.0, 0.0), |r| (r.width() / 2.0, r.height() / 2.0));
            let mut view = viewport.borrow_mut();
            *view = view.zoom(factor, middle, *whole.borrow());
            drop(view);
            redraw.force_update();
        })
    };
    let back = {
        let (on_go, id) = (props.on_go.clone(), props.id.clone());
        Callback::from(move |_| on_go.emit(Screen::Result { id: id.clone() }))
    };

    let view = *viewport.borrow();
    let body = match &*data {
        None => {
            html! { <p>{ match lang { Lang::En => "Loading the picture...", Lang::Pl => "Wczytywanie zdjęcia..." } }</p> }
        }
        Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
        Some(Ok(loaded)) => {
            let (width, height) = (loaded.detections.width, loaded.detections.height);
            let style = format!(
                "width: {width}px; height: {height}px; transform: translate({}px, {}px) scale({}); transform-origin: 0 0;",
                view.x, view.y, view.scale
            );
            let rings = loaded.detections.detections.iter().filter_map(|light| {
                let mark = mark_of(light)?;
                let (x, y) = view.to_screen((light.x as f64, light.y as f64));
                let class = match mark {
                    Mark::Found => "ring found",
                    Mark::NotFound => "ring missing",
                    Mark::Rejected => "ring rejected",
                };
                Some(html! {
                    <g key={light.index}>
                        <circle class={class} cx={x.to_string()} cy={y.to_string()} r={RING.to_string()} />
                        if mark == Mark::Rejected {
                            <path class="cross" d={format!("M{} {}L{} {}M{} {}L{} {}", x - RING, y - RING, x + RING, y + RING, x - RING, y + RING, x + RING, y - RING)} />
                        }
                    </g>
                })
            });
            html! {
                <div class="canvas" ref={container.clone()}
                    onpointerdown={on_down} onpointermove={on_move} onpointerup={on_up.clone()}
                    onpointercancel={on_up} onwheel={on_wheel}>
                    <img src={loaded.image_url.clone()} style={style} draggable="false"
                        onload={Callback::from({ let fit = fit.clone(); move |_| fit.emit(()) })} />
                    <svg class="marks">{ for rings }</svg>
                </div>
            }
        }
    };
    let counts = match &*data {
        Some(Ok(loaded)) => {
            let lights = &loaded.detections.detections;
            let found = lights
                .iter()
                .filter(|l| l.detected && !l.rejected && !l.skipped)
                .count();
            let rejected = lights.iter().filter(|l| l.rejected).count();
            let missing = lights.iter().filter(|l| !l.detected && !l.skipped).count();
            words::review_counts(lang, found, missing, rejected)
        }
        _ => String::new(),
    };

    html! {
        <div class="review">
            <div class="toolbar">
                <button class="secondary" onclick={back}>{ match lang { Lang::En => "Back", Lang::Pl => "Wstecz" } }</button>
                <strong>{ words::review_view_heading(lang, props.view) }</strong>
                <span>{ counts }</span>
                <button class="secondary" onclick={zoom_button(0.8)}>{"-"}</button>
                <button class="secondary" onclick={zoom_button(1.25)}>{"+"}</button>
            </div>
            { body }
            <p class="hint">{ match lang {
                Lang::En => "Green: found. Red: not found. Crossed: rejected. Tap a green ring to reject that detection (a reflection, something which moved), tap a crossed one to take it back.",
                Lang::Pl => "Zielone: wykryte. Czerwone: niewykryte. Przekreślone: odrzucone. Stuknij zielony okrąg, aby odrzucić wykrycie (np. odbicie lub ruch), lub przekreślony, aby je przywrócić.",
            } }</p>
            if let Some(message) = &*notice { <p class="error">{ message.clone() }</p> }
        </div>
    }
}
