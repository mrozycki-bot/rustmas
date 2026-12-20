use log::error;
use rustmas_visualizer::{CameraControl, CameraView};
use rustmas_webapi_client::RustmasApiClient;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{EventTarget, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent};
use yew::{Callback, Html, html};

fn is_text_input(target: Option<EventTarget>) -> bool {
    let Some(target) = target else {
        return false;
    };
    let Ok(element) = target.dyn_into::<HtmlElement>() else {
        return false;
    };
    if element.is_content_editable() {
        return true;
    }
    match element.tag_name().as_str() {
        "TEXTAREA" | "SELECT" => true,
        "INPUT" => {
            if let Ok(input) = element.dyn_into::<HtmlInputElement>() {
                !matches!(
                    input.type_().as_str(),
                    "range"
                        | "button"
                        | "submit"
                        | "reset"
                        | "checkbox"
                        | "radio"
                        | "color"
                        | "file"
                )
            } else {
                true
            }
        }
        _ => false,
    }
}

fn shortcut_view(event: &KeyboardEvent) -> Option<CameraView> {
    if event.ctrl_key() || event.alt_key() || event.meta_key() || event.repeat() {
        return None;
    }
    if is_text_input(event.target()) {
        return None;
    }
    match event.key().as_str() {
        "f" | "F" => Some(CameraView::Front),
        "r" | "R" => Some(CameraView::Right),
        "b" | "B" => Some(CameraView::Back),
        "l" | "L" => Some(CameraView::Left),
        _ => None,
    }
}

#[yew::function_component(Visualizer)]
pub fn visualizer() -> Html {
    let api = yew::use_context::<RustmasApiClient>().expect("gateway to be created");
    let loaded = yew::use_mut_ref(|| false);
    let camera_control = yew::use_mut_ref(|| None::<CameraControl>);

    let points_loaded = Callback::from({
        let api = api.clone();
        let loaded = loaded.clone();
        let camera_control = camera_control.clone();
        move |points| {
            let api = api.clone();
            let (control, receiver) = CameraControl::channel();
            *camera_control.borrow_mut() = Some(control);
            wasm_bindgen_futures::spawn_local(async move {
                rustmas_visualizer::run_with_camera_control(api, points, Some(receiver));
            });
            *loaded.borrow_mut() = true;
        }
    });

    yew::use_effect_with((), {
        let camera_control = camera_control.clone();
        move |_| {
            let listener = web_sys::window().and_then(|window| {
                let closure = Closure::<dyn Fn(KeyboardEvent)>::new(move |event: KeyboardEvent| {
                    if let Some(view) = shortcut_view(&event)
                        && let Some(control) = camera_control.borrow().as_ref()
                    {
                        event.prevent_default();
                        control.set_view(view);
                    }
                });
                window
                    .add_event_listener_with_callback("keydown", closure.as_ref().unchecked_ref())
                    .ok()
                    .map(|()| (window, closure))
            });

            move || {
                if let Some((window, closure)) = listener {
                    let _ = window.remove_event_listener_with_callback(
                        "keydown",
                        closure.as_ref().unchecked_ref(),
                    );
                }
            }
        }
    });

    yew::use_effect({
        let api = api.clone();
        move || {
            if !(*loaded.borrow()) {
                wasm_bindgen_futures::spawn_local(async move {
                    match api.get_points().await {
                        Ok(points) => points_loaded.emit(points),
                        Err(e) => error!("Failed to load points for visualizer, reason: {}", e),
                    }
                })
            }

            // Do nothing on cleanup
            || {}
        }
    });

    html! {
        <section class="visualizer-container">
            <canvas id="visualizer"
                oncontextmenu={Callback::from(|e: MouseEvent| e.prevent_default())}
                onmousedown={Callback::from(|e: MouseEvent| {
                    if e.button() == 1 {
                        e.prevent_default();
                    }
                })}
            ></canvas>
        </section>
    }
}
