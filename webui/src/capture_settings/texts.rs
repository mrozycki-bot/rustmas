//! How captures are described, in the language of the page.

use js_sys::{Array, Date, Intl::NumberFormat, Object, Reflect};
use wasm_bindgen::JsValue;
use webapi_model::capture::{
    CaptureKind, CaptureRecalculation, CaptureSessionSummary, CaptureSource, CaptureUsage,
    CaptureView,
};
use yew::{Html, html};

use super::{is_active, is_damaged};
use crate::i18n::Translator;

fn options(pairs: &[(&str, JsValue)]) -> Object {
    let options = Object::new();
    for (name, value) in pairs {
        let _ = Reflect::set(&options, &(*name).into(), value);
    }
    options
}

/// A time of the backend, which is in UTC, in the time zone of the browser.
pub fn date(t: &Translator, created_at: &str) -> String {
    let date = Date::new(&created_at.into());
    if date.get_time().is_nan() {
        return created_at.to_owned();
    }
    let options = options(&[("dateStyle", "long".into()), ("timeStyle", "short".into())]);
    date.to_locale_string(t.locale().code(), &options).into()
}

fn number(t: &Translator, value: f64, digits: u32) -> String {
    let options = options(&[
        ("minimumFractionDigits", digits.into()),
        ("maximumFractionDigits", digits.into()),
    ]);
    let locales = Array::of1(&t.locale().code().into());
    NumberFormat::new(&locales, &options)
        .format()
        .call1(&JsValue::UNDEFINED, &value.into())
        .ok()
        .and_then(|text| text.as_string())
        .unwrap_or_else(|| format!("{value:.*}", digits as usize))
}

pub fn size(t: &Translator, bytes: u64) -> String {
    let bytes = bytes as f64;
    let (value, digits, unit) = match bytes {
        b if b >= 1e9 => (b / 1e9, 1, "GB"),
        b if b >= 1e6 => (b / 1e6, 0, "MB"),
        b => ((b / 1e3).ceil(), 0, "kB"),
    };
    format!("{}\u{a0}{unit}", number(t, value, digits))
}

pub fn title(t: &Translator, capture: &CaptureSessionSummary) -> String {
    match (&capture.name, &capture.created_at) {
        (Some(name), _) => name.clone(),
        _ if capture.source == CaptureSource::Imported => t.t("capture-imported"),
        (None, Some(created_at)) => date(t, created_at),
        // A damaged one.
        (None, None) => capture.id.clone(),
    }
}

/// When it was made, unless the title says that already, and of what.
pub fn meta(t: &Translator, capture: &CaptureSessionSummary) -> String {
    let mut parts = Vec::new();
    let title_is_date = capture.name.is_none() && capture.source == CaptureSource::Captured;
    if let Some(created_at) = &capture.created_at
        && !title_is_date
    {
        parts.push(date(t, created_at));
    }
    if capture.source == CaptureSource::Captured
        && let Some(kind) = capture.kind
    {
        parts.push(t.t(match kind {
            CaptureKind::ThreeD => "capture-3d",
            CaptureKind::TwoD => "capture-2d",
        }));
    }
    if let Some(count) = capture.light_count {
        parts.push(t.t_args("capture-lights", &[("count", count.into())]));
    }
    if is_damaged(capture) {
        parts.push(size(t, capture.size_bytes));
    } else if capture.source == CaptureSource::Imported {
        parts.push(t.t("capture-positions-only"));
    } else if capture.pictures {
        let size = size(t, capture.size_bytes);
        parts.push(t.t_args("capture-pictures", &[("size", size.into())]));
    } else {
        parts.push(t.t("capture-no-pictures"));
    }
    parts.join(" · ")
}

pub fn percent(done: usize, total: usize) -> usize {
    (done * 100).checked_div(total).unwrap_or(0)
}

/// What there is to know about a capture at a glance.
pub fn marks(t: &Translator, capture: &CaptureSessionSummary) -> Html {
    let mut marks: Vec<(&str, String)> = Vec::new();
    if capture.usage.is_in_use() {
        marks.push(("pill", t.t("capture-in-use")));
    }
    if capture.usage == CaptureUsage::InUseChanged {
        marks.push(("pill blue", t.t("capture-changed")));
    }
    if is_damaged(capture) {
        marks.push(("pill red", t.t("capture-damaged")));
    } else {
        if is_active(capture) {
            marks.push(("pill blue", t.t("capture-active")));
        }
        if let (false, Some(kind)) = (capture.complete, capture.kind) {
            let args = [
                ("done", capture.completed_views.len().into()),
                ("total", kind.views().len().into()),
            ];
            marks.push(("pill gray", t.t_args("capture-incomplete", &args)));
        }
        match &capture.recalculation {
            Some(CaptureRecalculation::Running { done, total }) => {
                let args = [("percent", percent(*done, *total).into())];
                marks.push(("pill blue", t.t_args("capture-recalculating", &args)));
            }
            Some(CaptureRecalculation::Failed { .. }) => {
                marks.push(("pill red", t.t("capture-recalculation-failed")));
            }
            None => {}
        }
        if capture.to_check > 0 {
            let args = [("count", capture.to_check.into())];
            marks.push(("pill red", t.t_args("capture-to-check", &args)));
        }
        if capture.outdated.detections || capture.outdated.positions {
            marks.push(("pill gray", t.t("capture-older")));
        }
        if capture.archived {
            marks.push(("pill gray", t.t("capture-archived")));
        }
    }
    html! { { for marks.into_iter().map(|(class, text)| html! { <span {class}>{ text }</span> }) } }
}

pub fn view(t: &Translator, view: CaptureView) -> String {
    t.t(match view {
        CaptureView::Front => "view-front",
        CaptureView::Right => "view-right",
        CaptureView::Back => "view-back",
        CaptureView::Left => "view-left",
    })
}
