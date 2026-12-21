//! The camera bar (desktop) or the View tab (phone).

use yew::{Callback, Html, Properties, html};

use crate::{
    i18n::use_t,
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
    let t = use_t();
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
        <section class={format!("dock window {}", props.class)} aria-label={t.t("camera")}>
            { window::panel_tab(&t.t("camera")) }
            <div class="grp">
                <span class="grp-title phone-only">{ t.t("camera-view") }</span>
                { for View::ALL.iter().map(|(v, label, key)| {
                    let label = t.t(label);
                    let hint = t.t_args(
                        "view-button-hint",
                        &[("view", label.as_str().into()), ("key", (*key).into())],
                    );
                    html! {
                        <button type="button" class="btn view" title={hint} onclick={view(*v)}>
                            { label }<kbd class="desktop-only">{ *key }</kbd>
                        </button>
                    }
                }) }
            </div>
            if full {
                <span class="sep desktop-only" aria-hidden="true"></span>
                <div class="grp">
                    <button type="button" class={if props.auto_rotate { "btn auto on" } else { "btn auto" }}
                        aria-pressed={props.auto_rotate.to_string()} onclick={toggle_auto}>
                        { icons::rotate() }{ t.t("auto-rotate") }
                    </button>
                    <button type="button" class="btn ico" aria-label={t.t("zoom-out")}
                        title={t.t("zoom-out")} onclick={zoom(1.0 / 1.15)}>{ icons::minus() }</button>
                    <button type="button" class="btn ico" aria-label={t.t("zoom-in")}
                        title={t.t("zoom-in")} onclick={zoom(1.15)}>{ icons::plus() }</button>
                    <button type="button" class="btn" onclick={reset}>{ t.t("camera-reset") }</button>
                </div>
                if let Some(mode) = props.drag_mode {
                    <div class="grp segmented" role="radiogroup" aria-label={t.t("drag-mode")}>
                        { for [(DragMode::Orbit, "drag-orbits"), (DragMode::Paint, "drag-paints")]
                            .into_iter().map(|(m, label)| {
                                let on = m == mode;
                                let onclick = {
                                    let on_drag_mode = props.on_drag_mode.clone();
                                    Callback::from(move |_| on_drag_mode.emit(m))
                                };
                                html! {
                                    <button type="button" role="radio" aria-checked={on.to_string()}
                                        class={if on { "item sel" } else { "item" }} {onclick}>
                                        { t.t(label) }
                                    </button>
                                }
                            }) }
                    </div>
                }
                <p class="hint phone-only">{ t.t("camera-hint") }</p>
            }
        </section>
    }
}
