//! A picture which can be panned and zoomed (fingers, mouse wheel or the buttons), with marks
//! drawn over it in screen pixels, so that they keep their size at every zoom.

use js_sys::{Array, Uint8Array};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{
    AddEventListenerOptions, Blob, BlobPropertyBag, Element, PointerEvent, Url, WheelEvent,
};
use yew::prelude::*;

use crate::Viewport;

/// How far a finger moves before it is a pan and not a tap, in screen pixels.
const PAN_THRESHOLD: f64 = 8.0;

/// An object URL for the bytes of a picture, which the `<img>` then decodes, honouring the EXIF
/// orientation. Give it back with [`Url::revoke_object_url`] once it is no longer shown.
pub fn picture_url(bytes: &[u8]) -> Result<String, String> {
    let mime = if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else {
        "image/png"
    };
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    let parts = Array::of1(&Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|e| format!("{e:?}"))?;
    Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))
}

#[derive(Default)]
struct Gesture {
    /// Pointer ID, position.
    pointers: Vec<(i32, (f64, f64))>,
    start: (f64, f64),
    moved: bool,
}

#[derive(Properties, PartialEq)]
pub struct CanvasProps {
    pub image_url: AttrValue,
    /// Of the picture, in its pixels.
    pub width: u32,
    pub height: u32,
    /// Draws the marks, as SVG elements in screen pixels, for where the picture is.
    pub marks: Callback<Viewport, Html>,
    /// A tap: where the picture is, and the screen point within the canvas.
    #[prop_or_default]
    pub on_tap: Option<Callback<(Viewport, (f64, f64))>>,
    /// A picture point to show close up (zoomed by `focus_zoom`), instead of the whole picture.
    /// The view is set again when this or the picture changes.
    #[prop_or_default]
    pub focus: Option<(f64, f64)>,
    #[prop_or(4.0)]
    pub focus_zoom: f64,
    /// The style of the buttons.
    pub button_class: AttrValue,
    /// What the buttons are called for those who don't see them.
    #[prop_or_default]
    pub zoom_out_label: Option<AttrValue>,
    #[prop_or_default]
    pub zoom_in_label: Option<AttrValue>,
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[function_component(Canvas)]
pub fn canvas(props: &CanvasProps) -> Html {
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

    // Fits the picture into the area, or shows the focus close up.
    let fit = {
        let (container, viewport, whole, redraw) = (
            container.clone(),
            viewport.clone(),
            whole.clone(),
            redraw.clone(),
        );
        let (size, focus, focus_zoom) = (
            (f64::from(props.width), f64::from(props.height)),
            props.focus,
            props.focus_zoom,
        );
        Callback::from(move |()| {
            let Some(element) = container.cast::<Element>() else {
                return;
            };
            let rect = element.get_bounding_client_rect();
            let area = (rect.width(), rect.height());
            if area.0 <= 0.0 || area.1 <= 0.0 || size.0 <= 0.0 || size.1 <= 0.0 {
                return;
            }
            let fitted = Viewport::fit(area, size);
            *whole.borrow_mut() = fitted;
            *viewport.borrow_mut() = match focus {
                Some(point) => Viewport::centred_on(fitted, area, point, focus_zoom),
                None => fitted,
            };
            redraw.force_update();
        })
    };
    {
        let fit = fit.clone();
        use_effect_with(
            (
                props.image_url.clone(),
                props.width,
                props.height,
                props.focus.map(|(x, y)| (x.to_bits(), y.to_bits())),
            ),
            move |_| {
                fit.emit(());
                || ()
            },
        );
    }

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
        let (gesture, point_of, viewport, on_tap) = (
            gesture.clone(),
            point_of.clone(),
            viewport.clone(),
            props.on_tap.clone(),
        );
        Callback::from(move |event: PointerEvent| {
            let point = point_of(&event);
            let mut gesture = gesture.borrow_mut();
            let was_tap = gesture.pointers.len() == 1 && !gesture.moved;
            gesture.pointers.retain(|(id, _)| *id != event.pointer_id());
            if !was_tap || event.type_() == "pointercancel" {
                return;
            }
            if let Some(on_tap) = &on_tap {
                on_tap.emit((*viewport.borrow(), point));
            }
        })
    };
    // Not through Yew, which listens on the body: browsers don't let such a listener keep the page
    // from scrolling.
    {
        let (viewport, whole, redraw) = (viewport.clone(), whole.clone(), redraw.clone());
        use_effect_with(container.clone(), move |container| {
            let element = container.cast::<Element>();
            let on_wheel = element.clone().map(|element| {
                Closure::<dyn Fn(WheelEvent)>::new(move |event: WheelEvent| {
                    event.prevent_default();
                    let rect = element.get_bounding_client_rect();
                    let around = (
                        f64::from(event.client_x()) - rect.left(),
                        f64::from(event.client_y()) - rect.top(),
                    );
                    let factor = if event.delta_y() < 0.0 { 1.25 } else { 0.8 };
                    let mut view = viewport.borrow_mut();
                    *view = view.zoom(factor, around, *whole.borrow());
                    drop(view);
                    redraw.force_update();
                })
            });
            if let (Some(element), Some(on_wheel)) = (&element, &on_wheel) {
                let options = AddEventListenerOptions::new();
                options.set_passive(false);
                let _ = element.add_event_listener_with_callback_and_add_event_listener_options(
                    "wheel",
                    on_wheel.as_ref().unchecked_ref(),
                    &options,
                );
            }
            move || {
                if let (Some(element), Some(on_wheel)) = (&element, &on_wheel) {
                    let _ = element.remove_event_listener_with_callback(
                        "wheel",
                        on_wheel.as_ref().unchecked_ref(),
                    );
                }
            }
        });
    }
    let zoom_button = |factor: f64| {
        let (viewport, whole, redraw, container) = (
            viewport.clone(),
            whole.clone(),
            redraw.clone(),
            container.clone(),
        );
        Callback::from(move |event: MouseEvent| {
            event.stop_propagation();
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
    // Pointers on the buttons must not start a pan or count as a tap on the picture.
    let keep = Callback::from(|event: PointerEvent| event.stop_propagation());

    let view = *viewport.borrow();
    let style = format!(
        "width: {}px; height: {}px; transform: translate({}px, {}px) scale({}); transform-origin: 0 0;",
        props.width, props.height, view.x, view.y, view.scale
    );
    html! {
        <div class="canvas" ref={container.clone()}
            onpointerdown={on_down} onpointermove={on_move} onpointerup={on_up.clone()}
            onpointercancel={on_up}>
            <img src={props.image_url.clone()} style={style} draggable="false"
                onload={Callback::from(move |_| fit.emit(()))} />
            <svg class="marks">{ props.marks.emit(view) }</svg>
            <div class="zoom-buttons" onpointerdown={keep.clone()} onpointerup={keep}>
                <button type="button" class={props.button_class.clone()}
                    aria-label={props.zoom_out_label.clone()} onclick={zoom_button(0.8)}>{"-"}</button>
                <button type="button" class={props.button_class.clone()}
                    aria-label={props.zoom_in_label.clone()} onclick={zoom_button(1.25)}>{"+"}</button>
            </div>
        </div>
    }
}
