//! Marking the trunk on the reference pictures of a finished 3D capture, so that the positions are
//! centered on it and not on the outermost lights.

use rustmas_capture_review::{Canvas, Viewport, pixel_at};
use rustmas_configurator_app_bridge::Translator;
use serde_json::json;
use wasm_bindgen_futures::spawn_local;
use web_sys::Url;
use webapi_model::capture::{CapturePoint, CaptureView, CaptureViewDetections};
use yew::prelude::*;

use crate::{
    app::Screen,
    review::{Loaded, load},
    tauri, words,
};

/// Radius of the mark, in screen pixels.
const RING: f64 = 11.0;
/// Longer than any screen, in screen pixels.
const LINE: f64 = 10_000.0;

const VIEWS: [CaptureView; 4] = [
    CaptureView::Front,
    CaptureView::Right,
    CaptureView::Back,
    CaptureView::Left,
];

#[derive(Properties, PartialEq)]
pub struct TrunkProps {
    pub id: String,
    pub view: CaptureView,
    pub on_go: Callback<Screen>,
}

/// The parent of [`ViewTrunk`], which starts anew for every view: an answer about one view is
/// never shown for another.
#[function_component(Trunk)]
pub fn trunk(props: &TrunkProps) -> Html {
    let key = props.view.to_string();
    html! { <ViewTrunk key={key} id={props.id.clone()} view={props.view} on_go={props.on_go.clone()} /> }
}

#[function_component(ViewTrunk)]
fn view_trunk(props: &TrunkProps) -> Html {
    let t = use_context::<Translator>().unwrap_or_default();
    let data = use_state(|| None::<Result<Loaded, String>>);
    let notice = use_state(|| None::<String>);
    let busy = use_state(|| false);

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

    // Saves the mark, for the attempt which was looked at. One at a time, so that the last tap wins.
    let save = {
        let (id, view) = (props.id.clone(), props.view);
        let (data, notice, busy, t) = (data.clone(), notice.clone(), busy.clone(), t.clone());
        Callback::from(move |trunk: Option<CapturePoint>| {
            let Some(Ok(loaded)) = &*data else { return };
            if *busy {
                return;
            }
            busy.set(true);
            let (attempt, image_url) = (loaded.detections.attempt, loaded.image_url.clone());
            let (id, data, notice, busy, t) = (
                id.clone(),
                data.clone(),
                notice.clone(),
                busy.clone(),
                t.clone(),
            );
            spawn_local(async move {
                let answer = tauri::call::<CaptureViewDetections>(
                    "view_trunk",
                    json!({ "id": id, "view": view, "trunk": trunk, "attempt": attempt }),
                )
                .await;
                match answer {
                    Ok(detections) => {
                        data.set(Some(Ok(Loaded {
                            detections,
                            image_url,
                        })));
                        notice.set(None);
                    }
                    // The view has been redone.
                    Err(error) if error.contains("HTTP 409") => {
                        notice.set(Some(t.t("trunk-outdated")));
                        data.set(Some(load(id, view).await));
                    }
                    Err(error) => notice.set(Some(error)),
                }
                busy.set(false);
            });
        })
    };

    let back = {
        let (on_go, id) = (props.on_go.clone(), props.id.clone());
        Callback::from(move |_| on_go.emit(Screen::Result { id: id.clone() }))
    };
    let mark = match &*data {
        Some(Ok(loaded)) => loaded.detections.trunk,
        _ => None,
    };
    let remove = {
        let save = save.clone();
        Callback::from(move |_| save.emit(None))
    };

    let body = match &*data {
        None => html! { <p>{ t.t("review-loading") }</p> },
        Some(Err(error)) => html! { <p class="error">{ error.clone() }</p> },
        Some(Ok(loaded)) => {
            let (width, height) = (loaded.detections.width, loaded.detections.height);
            let marks = Callback::from(move |view: Viewport| {
                let Some(mark) = mark else {
                    return html! {};
                };
                // The middle of the pixel.
                let (x, y) = view.to_screen((f64::from(mark.x) + 0.5, f64::from(mark.y) + 0.5));
                html! {
                    <>
                        <path class="trunk-line" d={format!("M{x} {}L{x} {}M{x} {}L{x} {}", y - RING, y - LINE, y + RING, y + LINE)} />
                        <circle class="ring trunk" cx={x.to_string()} cy={y.to_string()} r={RING.to_string()} />
                    </>
                }
            });
            let on_tap = {
                let save = save.clone();
                Callback::from(move |(view, point): (Viewport, (f64, f64))| {
                    if let Some(pixel) = pixel_at(view.to_picture(point), width, height) {
                        save.emit(Some(pixel));
                    }
                })
            };
            html! {
                <Canvas image_url={loaded.image_url.clone()} width={width} height={height}
                    marks={marks} on_tap={on_tap} button_class="secondary" />
            }
        }
    };
    let state = match (&*data, mark) {
        _ if *busy => t.t("trunk-saving"),
        (Some(Ok(_)), Some(_)) => t.t("trunk-marked"),
        (Some(Ok(_)), None) => t.t("trunk-not-marked"),
        _ => String::new(),
    };

    html! {
        <div class="review">
            <div class="toolbar">
                <button class="secondary" onclick={back} disabled={*busy}>{ t.t("trunk-done") }</button>
                <strong>{ words::trunk_heading(&t, props.view) }</strong>
                <span>{ state }</span>
                <button class="secondary" onclick={remove} disabled={mark.is_none() || *busy}>{ t.t("trunk-remove") }</button>
            </div>
            <div class="toolbar">
                { for VIEWS.into_iter().map(|view| {
                    let (on_go, id) = (props.on_go.clone(), props.id.clone());
                    let go = Callback::from(move |_| on_go.emit(Screen::Trunk { id: id.clone(), view }));
                    html! {
                        <button class="secondary" onclick={go} disabled={view == props.view || *busy}>
                            { words::view_label(&t, view) }
                        </button>
                    }
                }) }
            </div>
            { body }
            <p class="hint">{ t.t("trunk-hint") }</p>
            if let Some(message) = &*notice { <p class="error">{ message.clone() }</p> }
        </div>
    }
}
