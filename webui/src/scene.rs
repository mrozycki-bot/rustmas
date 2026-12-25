//! The 3D view behind the panels, and the handle the camera controls use.

use std::{cell::RefCell, rc::Rc};

use rustmas_webapi_client::state::PointsInUse;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{EventTarget, HtmlElement, HtmlInputElement, KeyboardEvent};
use yew::Properties;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Front,
    Right,
    Back,
    Left,
}

impl View {
    pub const ALL: [(View, &'static str, &'static str); 4] = [
        (View::Front, "view-front", "F"),
        (View::Right, "view-right", "R"),
        (View::Back, "view-back", "B"),
        (View::Left, "view-left", "L"),
    ];
}

/// Where the tree sits in the canvas, in fractions of its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Focus {
    pub cx: f32,
    pub cy: f32,
    /// The tree's height.
    pub h: f32,
}

#[cfg(feature = "visualizer")]
type Backend = rustmas_visualizer::Visualizer;
#[cfg(not(feature = "visualizer"))]
type Backend = ();

/// Controls the camera of the running visualizer; does nothing before it runs or without one.
#[derive(Clone, Default)]
pub struct SceneHandle(Rc<RefCell<Option<Backend>>>);

impl PartialEq for SceneHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(feature = "visualizer")]
impl SceneHandle {
    /// Whether the camera has auto-rotate, zoom, reset and drag modes.
    pub const FULL_CAMERA: bool = true;

    fn with(&self, f: impl FnOnce(&rustmas_visualizer::Visualizer)) {
        if let Some(visualizer) = self.0.borrow().as_ref() {
            f(visualizer);
        }
    }

    pub fn set_view(&self, view: View) {
        use rustmas_visualizer::CameraView;
        self.with(|v| {
            v.set_view(match view {
                View::Front => CameraView::Front,
                View::Right => CameraView::Right,
                View::Back => CameraView::Back,
                View::Left => CameraView::Left,
            })
        });
    }

    pub fn zoom(&self, factor: f32) {
        self.with(|v| v.zoom(factor));
    }

    pub fn set_auto_rotate(&self, on: bool) {
        self.with(|v| v.set_auto_rotate(on));
    }

    pub fn reset(&self) {
        self.with(|v| v.reset_camera());
    }
}

#[cfg(not(feature = "visualizer"))]
impl SceneHandle {
    pub const FULL_CAMERA: bool = false;

    pub fn set_view(&self, _view: View) {}

    pub fn zoom(&self, _factor: f32) {}

    pub fn set_auto_rotate(&self, _on: bool) {}

    pub fn reset(&self) {}
}

/// Whether the user asks for less motion.
pub fn prefers_reduced_motion() -> bool {
    web_sys::window()
        .and_then(|w| {
            w.match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten()
        })
        .is_some_and(|m| m.matches())
}

pub fn is_text_input(target: Option<EventTarget>) -> bool {
    let Some(element) = target.and_then(|t| t.dyn_into::<HtmlElement>().ok()) else {
        return false;
    };
    if element.is_content_editable() {
        return true;
    }
    match element.tag_name().as_str() {
        "TEXTAREA" | "SELECT" => true,
        "INPUT" => element
            .dyn_into::<HtmlInputElement>()
            .map(|input| {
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
            })
            .unwrap_or(true),
        _ => false,
    }
}

/// The view a key press asks for: F, R, B or L, not while typing.
pub fn shortcut_view(event: &KeyboardEvent) -> Option<View> {
    if event.ctrl_key() || event.alt_key() || event.meta_key() || event.repeat() {
        return None;
    }
    // Something on the page has taken the key.
    if event.default_prevented() || is_text_input(event.target()) {
        return None;
    }
    match event.key().as_str() {
        "f" | "F" => Some(View::Front),
        "r" | "R" => Some(View::Right),
        "b" | "B" => Some(View::Back),
        "l" | "L" => Some(View::Left),
        _ => None,
    }
}

/// Listens to F, R, B and L on the window while mounted; `on_view` is told of each.
#[yew::hook]
pub fn use_view_shortcuts(handle: SceneHandle, on_view: yew::Callback<()>) {
    yew::use_effect_with(handle, move |handle| {
        let handle = handle.clone();
        let listener = web_sys::window().and_then(|window| {
            let closure = Closure::<dyn Fn(KeyboardEvent)>::new(move |event: KeyboardEvent| {
                if let Some(view) = shortcut_view(&event) {
                    event.prevent_default();
                    handle.set_view(view);
                    on_view.emit(());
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
    });
}

#[derive(Properties, PartialEq)]
pub struct SceneProps {
    pub handle: SceneHandle,
    /// Which positions of the lights are in use, if known. They are fetched again when it changes.
    pub points: Option<PointsInUse>,
    pub focus: Focus,
    /// Dragging paints (sends pointer events to the animation) instead of orbiting.
    pub paint: bool,
    /// Fewer needles.
    pub phone: bool,
    /// The user moved the camera (auto-rotate stops).
    pub on_interact: yew::Callback<()>,
}

#[cfg(feature = "visualizer")]
pub use visualizer_scene::Scene;

#[cfg(not(feature = "visualizer"))]
#[yew::function_component(Scene)]
pub fn scene(_props: &SceneProps) -> yew::Html {
    yew::html! {}
}

#[cfg(feature = "visualizer")]
mod visualizer_scene {
    use std::collections::HashMap;

    use animation_api::event::Event;
    use rustmas_visualizer::{Options, Visualizer};
    use rustmas_webapi_client::RustmasApiClient;
    use wasm_bindgen::{JsCast, closure::Closure};
    use web_sys::{AddEventListenerOptions, HtmlCanvasElement, PointerEvent, WheelEvent};
    use yew::{Callback, Html, html};

    use crate::i18n::use_t;

    /// Why the tree is not drawn.
    enum Problem {
        NoPoints,
        NoWebGl2,
        Other(String),
    }

    use super::{SceneProps, prefers_reduced_motion};

    #[derive(Default)]
    struct Pointers {
        down: HashMap<i32, (f64, f64)>,
        last: (f64, f64),
        pinch: f64,
        painting: bool,
    }

    impl Pointers {
        fn spread(&self) -> f64 {
            let mut points = self.down.values();
            match (points.next(), points.next()) {
                (Some(a), Some(b)) => (a.0 - b.0).hypot(a.1 - b.1),
                _ => 0.0,
            }
        }
    }

    fn send(api: &RustmasApiClient, event: Event) {
        let api = api.clone();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = api.send_event(event).await {
                log::error!("Failed to send a pointer event: {e}");
            }
        });
    }

    fn mouse_move(handle: &super::SceneHandle, x: f64, y: f64) -> Option<Event> {
        let visualizer = handle.0.borrow();
        let (ray_origin, ray_direction) = visualizer.as_ref()?.ray(x as f32, y as f32);
        Some(Event::MouseMove {
            ray_origin,
            ray_direction,
        })
    }

    #[yew::function_component(Scene)]
    pub fn scene(props: &SceneProps) -> Html {
        let api = yew::use_context::<RustmasApiClient>().expect("an API client");
        let canvas_ref = yew::use_node_ref();
        let message = yew::use_state(|| None::<Problem>);
        let t = use_t();
        let pointers = yew::use_mut_ref(Pointers::default);

        // Stop the visualizer when unmounted.
        yew::use_effect_with(props.handle.clone(), |handle| {
            let handle = handle.clone();
            move || drop(handle.0.borrow_mut().take())
        });

        // Start the visualizer once the points are known, and give it new ones.
        let shown = yew::use_mut_ref(Vec::new);
        yew::use_effect_with((props.handle.clone(), props.points.clone()), {
            let canvas_ref = canvas_ref.clone();
            let message = message.clone();
            let api = api.clone();
            let phone = props.phone;
            move |(handle, _)| {
                let handle = handle.clone();
                // Points in use before the latest change are not wanted anymore.
                let wanted = std::rc::Rc::new(std::cell::Cell::new(true));
                wasm_bindgen_futures::spawn_local({
                    let wanted = wanted.clone();
                    async move {
                        let points = api.get_points().await;
                        if !wanted.get() {
                            return;
                        }
                        let running = handle.0.borrow().is_some();
                        let points = match points {
                            Ok(points) => points,
                            Err(e) => {
                                log::error!("Failed to load the points: {e}");
                                if !running {
                                    message.set(Some(Problem::NoPoints));
                                }
                                return;
                            }
                        };
                        if running {
                            // The first message of the shared state usually brings nothing new.
                            if *shown.borrow() != points {
                                *shown.borrow_mut() = points.clone();
                                if let Some(visualizer) = handle.0.borrow().as_ref() {
                                    visualizer.set_points(points);
                                }
                            }
                            return;
                        }
                        let Some(canvas) = canvas_ref.cast::<HtmlCanvasElement>() else {
                            return;
                        };
                        let options = Options {
                            // The picture is drawn at half the CSS size: fewer needles do.
                            density: if phone { 0.3 } else { 0.45 },
                            pixel_size: 2.0,
                            reduced_motion: prefers_reduced_motion(),
                        };
                        match Visualizer::new(canvas, points.clone(), api.frames(), options) {
                            Ok(visualizer) => {
                                *shown.borrow_mut() = points;
                                *handle.0.borrow_mut() = Some(visualizer);
                                message.set(None);
                            }
                            Err(e) => {
                                log::error!("Cannot start the visualizer: {e}");
                                message.set(Some(match e {
                                    rustmas_visualizer::Error::NoWebGl2 => Problem::NoWebGl2,
                                    e => Problem::Other(e.to_string()),
                                }));
                            }
                        }
                    }
                });
                move || wanted.set(false)
            }
        });

        {
            let handle = props.handle.clone();
            yew::use_effect_with(props.focus, move |focus| {
                if let Some(v) = handle.0.borrow().as_ref() {
                    v.set_focus(rustmas_visualizer::Focus {
                        cx: focus.cx,
                        cy: focus.cy,
                        h: focus.h,
                    });
                }
            });
        }

        // Reduced motion can change while the page is open.
        yew::use_effect_with(props.handle.clone(), |handle| {
            let handle = handle.clone();
            let query = web_sys::window().and_then(|w| {
                w.match_media("(prefers-reduced-motion: reduce)")
                    .ok()
                    .flatten()
            });
            let listener = query.map(|query| {
                let closure = Closure::<dyn Fn()>::new({
                    let query = query.clone();
                    move || {
                        if let Some(v) = handle.0.borrow().as_ref() {
                            v.set_reduced_motion(query.matches());
                        }
                    }
                });
                let _ = query
                    .add_event_listener_with_callback("change", closure.as_ref().unchecked_ref());
                (query, closure)
            });
            move || {
                if let Some((query, closure)) = listener {
                    let _ = query.remove_event_listener_with_callback(
                        "change",
                        closure.as_ref().unchecked_ref(),
                    );
                }
            }
        });

        // The wheel zooms; the listener is not passive, so that the page does not scroll.
        yew::use_effect_with(props.handle.clone(), {
            let canvas_ref = canvas_ref.clone();
            let on_interact = props.on_interact.clone();
            move |handle| {
                let handle = handle.clone();
                let canvas = canvas_ref.cast::<HtmlCanvasElement>();
                let closure = Closure::<dyn Fn(WheelEvent)>::new(move |event: WheelEvent| {
                    event.prevent_default();
                    let delta = event.delta_y()
                        * match event.delta_mode() {
                            1 => 16.0,
                            2 => 400.0,
                            _ => 1.0,
                        };
                    handle.zoom((-delta * 0.0012).exp() as f32);
                    on_interact.emit(());
                });
                if let Some(canvas) = &canvas {
                    let options = AddEventListenerOptions::new();
                    options.set_passive(false);
                    let _ = canvas.add_event_listener_with_callback_and_add_event_listener_options(
                        "wheel",
                        closure.as_ref().unchecked_ref(),
                        &options,
                    );
                }
                move || {
                    if let Some(canvas) = canvas {
                        let _ = canvas.remove_event_listener_with_callback(
                            "wheel",
                            closure.as_ref().unchecked_ref(),
                        );
                    }
                }
            }
        });

        let onpointerdown = {
            let pointers = pointers.clone();
            let handle = props.handle.clone();
            let api = api.clone();
            let paint = props.paint;
            let on_interact = props.on_interact.clone();
            Callback::from(move |e: PointerEvent| {
                if e.pointer_type() == "mouse" && e.button() != 0 {
                    return;
                }
                if let Some(canvas) = e
                    .target()
                    .and_then(|t| t.dyn_into::<HtmlCanvasElement>().ok())
                {
                    let _ = canvas.set_pointer_capture(e.pointer_id());
                }
                let mut p = pointers.borrow_mut();
                let at = (e.offset_x() as f64, e.offset_y() as f64);
                p.down.insert(e.pointer_id(), at);
                p.last = at;
                match p.down.len() {
                    1 if paint => {
                        p.painting = true;
                        send(&api, Event::MouseDown);
                        if let Some(event) = mouse_move(&handle, at.0, at.1) {
                            send(&api, event);
                        }
                    }
                    1 => on_interact.emit(()),
                    _ => {
                        if p.painting {
                            p.painting = false;
                            send(&api, Event::MouseUp);
                        }
                        p.pinch = p.spread();
                        on_interact.emit(());
                    }
                }
            })
        };

        let onpointermove = {
            let pointers = pointers.clone();
            let handle = props.handle.clone();
            let api = api.clone();
            Callback::from(move |e: PointerEvent| {
                let mut p = pointers.borrow_mut();
                if !p.down.contains_key(&e.pointer_id()) {
                    return;
                }
                let at = (e.offset_x() as f64, e.offset_y() as f64);
                p.down.insert(e.pointer_id(), at);
                if p.down.len() >= 2 {
                    let spread = p.spread();
                    if p.pinch > 0.0 && spread > 0.0 {
                        handle.zoom((spread / p.pinch) as f32);
                    }
                    p.pinch = spread;
                    return;
                }
                let (dx, dy) = (at.0 - p.last.0, at.1 - p.last.1);
                p.last = at;
                if p.painting {
                    if let Some(event) = mouse_move(&handle, at.0, at.1) {
                        send(&api, event);
                    }
                } else if let Some(v) = handle.0.borrow().as_ref() {
                    v.orbit(dx as f32, dy as f32);
                }
            })
        };

        let onpointerup = {
            let pointers = pointers.clone();
            let api = api.clone();
            Callback::from(move |e: PointerEvent| {
                let mut p = pointers.borrow_mut();
                if p.down.remove(&e.pointer_id()).is_none() {
                    return;
                }
                p.pinch = 0.0;
                if let Some(at) = p.down.values().next() {
                    p.last = *at;
                }
                if p.painting && p.down.is_empty() {
                    p.painting = false;
                    send(&api, Event::MouseUp);
                }
            })
        };

        let class = if props.paint { "scene paint" } else { "scene" };
        let label = if props.paint {
            "3D view of the tree and its lights. Drag to paint on the lights, pinch or scroll to zoom."
        } else {
            "3D view of the tree and its lights. Drag to orbit, pinch or scroll to zoom."
        };
        html! {
            <>
                <canvas ref={canvas_ref} {class} role="img" aria-label={label}
                    onpointerdown={onpointerdown}
                    onpointermove={onpointermove}
                    onpointerup={onpointerup.clone()}
                    onpointercancel={onpointerup}
                    oncontextmenu={Callback::from(|e: yew::MouseEvent| e.prevent_default())}
                ></canvas>
                if let Some(problem) = &*message {
                    <p class="scene-message">{
                        match problem {
                            Problem::NoPoints => t.t("scene-no-points"),
                            Problem::NoWebGl2 => t.t("scene-no-webgl2"),
                            Problem::Other(e) => {
                                t.t_args("scene-error", &[("error", e.as_str().into())])
                            }
                        }
                    }</p>
                }
            </>
        }
    }
}
