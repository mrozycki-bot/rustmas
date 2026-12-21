//! The camera bar (desktop) or the View tab (phone).

use yew::{Callback, Html, Properties, html};

use crate::{
    icons,
    scene::{SceneHandle, View},
    window,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragMode {
    Orbit,
    Paint,
}

#[derive(Properties, PartialEq)]
pub struct CameraBarProps {
    pub handle: SceneHandle,
    pub auto_rotate: bool,
    pub on_auto_rotate: Callback<bool>,
    /// `Some` for an animation that takes pointer input.
    pub drag_mode: Option<DragMode>,
    pub on_drag_mode: Callback<DragMode>,
    /// Extra classes (`shown` on the phone's tab).
    pub class: &'static str,
}

#[yew::function_component(CameraBar)]
pub fn camera_bar(props: &CameraBarProps) -> Html {
    let full = SceneHandle::FULL_CAMERA;
    let view = |view: View| {
        let handle = props.handle.clone();
        let on_auto_rotate = props.on_auto_rotate.clone();
        Callback::from(move |_| {
            handle.set_view(view);
            if full {
                on_auto_rotate.emit(false);
            }
        })
    };
    let toggle_auto = {
        let on_auto_rotate = props.on_auto_rotate.clone();
        let on = props.auto_rotate;
        Callback::from(move |_| on_auto_rotate.emit(!on))
    };
    let zoom = |factor: f32| {
        let handle = props.handle.clone();
        Callback::from(move |_| handle.zoom(factor))
    };
    let reset = {
        let handle = props.handle.clone();
        let on_auto_rotate = props.on_auto_rotate.clone();
        Callback::from(move |_| {
            handle.reset();
            on_auto_rotate.emit(true);
        })
    };

    html! {
        <section class={format!("dock window {}", props.class)} aria-label="Camera">
            { window::panel_tab("Camera") }
            <div class="grp">
                <span class="grp-title phone-only">{ "Camera view" }</span>
                { for View::ALL.iter().map(|(v, label, key)| html! {
                    <button type="button" class="btn view" title={format!("{label} view ({key})")}
                        onclick={view(*v)}>
                        { *label }<kbd class="desktop-only">{ *key }</kbd>
                    </button>
                }) }
            </div>
            if full {
                <span class="sep desktop-only" aria-hidden="true"></span>
                <div class="grp">
                    <button type="button" class={if props.auto_rotate { "btn auto on" } else { "btn auto" }}
                        aria-pressed={props.auto_rotate.to_string()} onclick={toggle_auto}>
                        { icons::rotate() }{ "Auto-rotate" }
                    </button>
                    <button type="button" class="btn ico" aria-label="Zoom out" title="Zoom out"
                        onclick={zoom(1.0 / 1.15)}>{ icons::minus() }</button>
                    <button type="button" class="btn ico" aria-label="Zoom in" title="Zoom in"
                        onclick={zoom(1.15)}>{ icons::plus() }</button>
                    <button type="button" class="btn" onclick={reset}>{ "Reset" }</button>
                </div>
                if let Some(mode) = props.drag_mode {
                    <div class="grp segmented" role="radiogroup" aria-label="Dragging on the tree">
                        { for [(DragMode::Orbit, "Drag orbits"), (DragMode::Paint, "Drag paints")]
                            .into_iter().map(|(m, label)| {
                                let on = m == mode;
                                let onclick = {
                                    let on_drag_mode = props.on_drag_mode.clone();
                                    Callback::from(move |_| on_drag_mode.emit(m))
                                };
                                html! {
                                    <button type="button" role="radio" aria-checked={on.to_string()}
                                        class={if on { "item sel" } else { "item" }} {onclick}>
                                        { label }
                                    </button>
                                }
                            }) }
                    </div>
                }
                <p class="hint phone-only">{ "Drag the tree to orbit, pinch to zoom." }</p>
            }
        </section>
    }
}
