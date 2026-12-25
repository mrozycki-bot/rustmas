//! Dates in the language and time zone of the phone.

use js_sys::{Date, Object, Reflect};
use rustmas_configurator_app_bridge::Translator;
use wasm_bindgen::JsValue;

fn text(t: &Translator, date: &Date, time: bool) -> String {
    let options = Object::new();
    let set = |name: &str, value: &str| {
        let _ = Reflect::set(&options, &name.into(), &value.into());
    };
    set("dateStyle", "long");
    if time {
        set("timeStyle", "short");
    }
    let options: JsValue = options.into();
    let code = t.locale().code();
    match time {
        true => date.to_locale_string(code, &options),
        false => date.to_locale_date_string(code, &options),
    }
    .into()
}

pub fn today(t: &Translator) -> String {
    text(t, &Date::new_0(), false)
}

/// A time of the backend, which is in UTC.
pub fn local(t: &Translator, created_at: &str) -> Option<String> {
    let date = Date::new(&created_at.into());
    (!date.get_time().is_nan()).then(|| text(t, &date, true))
}
