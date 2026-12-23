//! Screen 5: the reference picture of a view with a ring for every light, to reject wrong
//! detections (a reflection, something which moved) and to take a rejection back.

use rustmas_configurator_app_bridge::Translator;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use web_sys::Url;
use webapi_model::capture::{CaptureView, CaptureViewDetections};
use yew::prelude::*;

use crate::{
    app::Screen,
    canvas::{Canvas, picture_url},
    geometry::{Change, Mark, change_for, light_at, mark_of},
    tauri, words,
};

/// How near to a ring a tap has to be, in screen pixels.
const TAP_RADIUS: f64 = 28.0;
/// Radius of a ring, in screen pixels.
const RING: f64 = 11.0;

/// The reference picture of a view, and what is known about it.
#[derive(Clone, PartialEq)]
pub struct Loaded {
    pub detections: CaptureViewDetections,
    pub image_url: String,
}

pub async fn load(id: String, view: CaptureView) -> Result<Loaded, String> {
    let detections: CaptureViewDetections =
        tauri::call("view_detections", json!({ "id": id, "view": view })).await?;
    let bytes = tauri::call_bytes("view_reference_raw", json!({ "id": id, "view": view })).await?;
    let image_url = picture_url(&bytes)?;
    Ok(Loaded {
        detections,
        image_url,
    })
}

/// Rejects or restores one light of the attempt which was looked at. `Ok(None)` if the view has
/// been redone meanwhile, so that what was looked at is outdated.
pub async fn change_light(
    id: &str,
    view: CaptureView,
    attempt: u32,
    change: Change,
) -> Result<Option<CaptureViewDetections>, String> {
    let (command, index) = match change {
        Change::Reject(index) => ("view_reject", index),
        Change::Restore(index) => ("view_restore", index),
    };
    let result = tauri::call::<CaptureViewDetections>(
        command,
        json!({ "id": id, "view": view, "lights": [index], "attempt": attempt }),
    )
    .await;
    match result {
        Ok(detections) => Ok(Some(detections)),
        Err(error) if error.contains("HTTP 409") => Ok(None),
        Err(error) => Err(error),
    }
}

/// Found, not found and rejected lights, as words.
pub fn counts(t: &Translator, detections: &CaptureViewDetections) -> String {
    let lights = &detections.detections;
    let found = lights
        .iter()
        .filter(|l| l.detected && !l.rejected && !l.skipped)
        .count();
    let rejected = lights.iter().filter(|l| l.rejected).count();
    let missing = lights.iter().filter(|l| !l.detected && !l.skipped).count();
    words::review_counts(t, found, missing, rejected)
}

#[derive(Properties, PartialEq)]
pub struct ReviewProps {
    pub id: String,
    pub view: CaptureView,
    pub on_go: Callback<Screen>,
}

#[function_component(Review)]
pub fn review(props: &ReviewProps) -> Html {
    let t = use_context::<Translator>().unwrap_or_default();
    let data = use_state(|| None::<Result<Loaded, String>>);
    let notice = use_state(|| None::<String>);

    {
        let data = data.clone();
        use_effect_with((props.id.clone(), props.view), move |(id, view)| {
            let (id, view) = (id.clone(), *view);
            spawn_local(async move { data.set(Some(load(id, view).await)) });
            || ()
        });
    }
    // The picture is given back when it is no longer shown.
    {
        let url = match &*data {
            Some(Ok(loaded)) => Some(loaded.image_url.clone()),
            _ => None,
        };
        use_effect_with(url, |url| {
            let url = url.clone();
            move || {
                if let Some(url) = url {
                    let _ = Url::revoke_object_url(&url);
                }
            }
        });
    }

    // Rejecting or restoring, with the attempt which was looked at.
    let change = {
        let (id, view) = (props.id.clone(), props.view);
        let (data, notice, t) = (data.clone(), notice.clone(), t.clone());
        Callback::from(move |change: Change| {
            let Some(Ok(loaded)) = &*data else { return };
            let attempt = loaded.detections.attempt;
            let (id, data, notice, t) = (id.clone(), data.clone(), notice.clone(), t.clone());
            spawn_local(async move {
                match change_light(&id, view, attempt, change).await {
                    Ok(Some(detections)) => {
                        if let Some(Ok(old)) = &*data {
                            data.set(Some(Ok(Loaded {
                                detections,
                                image_url: old.image_url.clone(),
                            })));
                        }
                        notice.set(None);
                    }
                    Ok(None) => {
                        notice.set(Some(t.t("review-outdated")));
                        data.set(Some(load(id, view).await));
                    }
                    Err(error) => notice.set(Some(error)),
                }
            });
        })
    };

    let back = {
        let (on_go, id) = (props.on_go.clone(), props.id.clone());
        Callback::from(move |_| on_go.emit(Screen::Result { id: id.clone() }))
    };
    let one_by_one = {
        let (on_go, id, view) = (props.on_go.clone(), props.id.clone(), props.view);
        Callback::from(move |_| {
            on_go.emit(Screen::Lights {
                id: id.clone(),
                view,
            })
        })
    };

    let body = match &*data {
        None => html! { <p>{ t.t("review-loading") }</p> },
        Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
        Some(Ok(loaded)) => {
            let lights = loaded.detections.detections.clone();
            let marks = Callback::from(move |view: crate::geometry::Viewport| {
                let rings = lights.iter().filter_map(|light| {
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
                html! { for rings }
            });
            let on_tap = {
                let (lights, change) = (loaded.detections.detections.clone(), change.clone());
                Callback::from(
                    move |(view, point): (crate::geometry::Viewport, (f64, f64))| {
                        let tap = view.to_picture(point);
                        let radius = TAP_RADIUS / view.scale;
                        if let Some(light) = light_at(&lights, tap, radius)
                            && let Some(action) = change_for(light)
                        {
                            change.emit(action);
                        }
                    },
                )
            };
            html! {
                <Canvas image_url={loaded.image_url.clone()}
                    width={loaded.detections.width} height={loaded.detections.height}
                    marks={marks} on_tap={on_tap} />
            }
        }
    };
    let counts = match &*data {
        Some(Ok(loaded)) => counts(&t, &loaded.detections),
        _ => String::new(),
    };

    html! {
        <div class="review">
            <div class="toolbar">
                <button class="secondary" onclick={back}>{ t.t("review-back") }</button>
                <strong>{ words::review_view_heading(&t, props.view) }</strong>
                <span>{ counts }</span>
                <button class="secondary" onclick={one_by_one}>{ t.t("review-one-by-one") }</button>
            </div>
            { body }
            <p class="hint">{ t.t("review-hint") }</p>
            if let Some(message) = &*notice { <p class="error">{ message.clone() }</p> }
        </div>
    }
}
