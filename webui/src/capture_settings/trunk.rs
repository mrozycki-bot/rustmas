//! Marking the trunk on the reference picture of a view, so that the positions are centered on it and
//! not on the outermost lights.

use rustmas_capture_review::{Canvas, Viewport, pixel_at};
use yew::{Callback, Html, html};

use super::{
    review::{ViewProps, picture_style, use_page_width},
    use_capture_api,
};
use crate::i18n::use_t;

/// Radius of the mark, in screen pixels.
const RING: f64 = 11.0;
/// Longer than any screen, in screen pixels.
const LINE: f64 = 10_000.0;

#[yew::function_component(Trunk)]
pub fn trunk(props: &ViewProps) -> Html {
    let t = use_t();
    let api = use_capture_api();
    let width = use_page_width();
    let mark = props.detections.trunk;
    let size = (props.detections.width, props.detections.height);
    let editable = props.editable && !*props.changes.changes.busy;

    let marks = Callback::from(move |view: Viewport| {
        let Some(mark) = mark else {
            return html! {};
        };
        // The middle of the pixel.
        let (x, y) = view.to_screen((f64::from(mark.x) + 0.5, f64::from(mark.y) + 0.5));
        let line = format!(
            "M{x} {}L{x} {}M{x} {}L{x} {}",
            y - RING,
            y - LINE,
            y + RING,
            y + LINE
        );
        html! {
            <>
                <path class="trunk-line" d={line} />
                <circle class="ring trunk" cx={x.to_string()} cy={y.to_string()} r={RING.to_string()} />
            </>
        }
    });
    let on_tap = editable.then(|| {
        let changes = props.changes.clone();
        Callback::from(move |(view, point): (Viewport, (f64, f64))| {
            if let Some(pixel) = pixel_at(view.to_picture(point), size.0, size.1) {
                changes.mark_trunk(Some(pixel));
            }
        })
    });
    let remove = {
        let changes = props.changes.clone();
        Callback::from(move |_| changes.mark_trunk(None))
    };
    let reference = api
        .reference_raw_url(&props.id, props.view, Some(props.detections.attempt))
        .unwrap_or_default();

    html! {
        <>
            <div class="picture" style={picture_style(&props.detections)}>
                <Canvas key={width} image_url={reference} {marks} {on_tap} button_class="btn ico"
                    width={size.0} height={size.1}
                    zoom_out_label={t.t("zoom-out")} zoom_in_label={t.t("zoom-in")} />
            </div>
            <div class="trunk-row">
                <p class="note tight">
                    <strong role="status">
                        { t.t(if mark.is_some() { "trunk-marked" } else { "trunk-not-marked" }) }
                    </strong>
                    { format!(" {}", t.t("trunk-hint")) }
                </p>
                <button type="button" class="btn" disabled={mark.is_none() || !editable}
                    onclick={remove}>{ t.t("trunk-remove") }</button>
            </div>
        </>
    }
}
