//! Controls for parameters of animations and event generators, drawn from their schema
//! (section 4.4 of the redesign plan). They are controlled: the value comes from the owner, and
//! every change goes back to it, with `true` when the change is final (`change`, a click) and
//! `false` while the user is still dragging (`input`).

mod debouncer;

pub use debouncer::Debouncer;

use animation_api::schema::{EnumOption, ParameterSchema, ValueSchema};
use lightfx::Color;
use rustmas_webapi_client::ParameterValue;
use wasm_bindgen::JsCast;
use web_sys::{HtmlInputElement, HtmlSelectElement};
use yew::{Callback, Html, Properties, TargetCast, html};

use crate::i18n::{Translator, use_t};

const MAX_SPEED: f64 = 5.0;

/// The speed slider goes from -2 to 2: linear up to 1x, then up to 5x.
fn raw_to_speed(raw: f64) -> f64 {
    if raw.abs() > 1.0 {
        ((raw.abs() - 1.0) * (MAX_SPEED - 1.0) + 1.0) * raw.signum()
    } else {
        raw
    }
}

fn speed_to_raw(speed: f64) -> f64 {
    if speed.abs() > 1.0 {
        ((speed.abs() - 1.0) / (MAX_SPEED - 1.0) + 1.0) * speed.signum()
    } else {
        speed
    }
}

/// Two decimals, or as many as the step has.
fn decimals(step: f64) -> usize {
    let text = format!("{:.6}", step.abs());
    let fraction = text.split('.').nth(1).unwrap_or("").trim_end_matches('0');
    fraction.len().max(2)
}

/// The colours offered as swatches before the custom one.
fn swatches(t: &Translator) -> Vec<(Color, String)> {
    [2200, 2400, 2600, 2800]
        .into_iter()
        .map(|k| {
            let label = t.t_args("color-warm-white", &[("kelvin", k.into())]);
            (Color::kelvin(k), label)
        })
        .chain([
            (Color::rgb(255, 255, 255), t.t("color-white")),
            (Color::rgb(255, 0, 0), t.t("color-red")),
            (Color::rgb(0, 255, 0), t.t("color-green")),
            (Color::rgb(0, 0, 255), t.t("color-blue")),
        ])
        .collect()
}

#[derive(Properties, PartialEq, Clone)]
pub struct ParameterControlProps {
    pub schema: ParameterSchema,
    pub value: Option<ParameterValue>,
    /// The new value, and whether the change is final.
    pub on_change: Callback<(ParameterValue, bool)>,
}

fn input_value(event: &web_sys::Event) -> Option<String> {
    event
        .target()
        .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
        .map(|i| i.value())
}

/// A range input; `to_value` turns its position into the parameter's value.
fn slider(
    label: &str,
    (min, max, step): (f64, f64, f64),
    position: f64,
    to_value: fn(f64) -> f64,
    on_change: &Callback<(ParameterValue, bool)>,
) -> Html {
    let emit = |done: bool| {
        let on_change = on_change.clone();
        move |event: web_sys::Event| {
            if let Some(v) = input_value(&event).and_then(|v| v.parse::<f64>().ok()) {
                on_change.emit((ParameterValue::Number(to_value(v)), done));
            }
        }
    };
    let oninput = Callback::from({
        let emit = emit(false);
        move |e: yew::InputEvent| emit(e.into())
    });
    let onchange = Callback::from(emit(true));
    html! {
        <label>
            <span class="sr-only">{ label }</span>
            <input type="range" min={min.to_string()} max={max.to_string()}
                step={step.to_string()} value={position.to_string()} {oninput} {onchange} />
        </label>
    }
}

fn choice(
    name: &str,
    values: &[EnumOption],
    selected: &str,
    props: &ParameterControlProps,
) -> Html {
    if values.len() <= 3 {
        html! {
            <div class="segmented" role="radiogroup" aria-label={name.to_owned()}>
                { for values.iter().map(|option| {
                    let on = option.value == selected;
                    let onclick = {
                        let on_change = props.on_change.clone();
                        let value = option.value.clone();
                        Callback::from(move |_| {
                            on_change.emit((ParameterValue::EnumOption(value.clone()), true))
                        })
                    };
                    html! {
                        <button type="button" role="radio" aria-checked={on.to_string()}
                            class={if on { "item sel" } else { "item" }}
                            title={option.description.clone()} {onclick}>
                            { &option.name }
                        </button>
                    }
                }) }
            </div>
        }
    } else {
        let onchange = {
            let on_change = props.on_change.clone();
            Callback::from(move |e: yew::Event| {
                let select: HtmlSelectElement = e.target_unchecked_into();
                on_change.emit((ParameterValue::EnumOption(select.value()), true));
            })
        };
        html! {
            <label>
                <span class="sr-only">{ name }</span>
                <select class="field" {onchange}>
                    { for values.iter().map(|option| html! {
                        <option value={option.value.clone()}
                            selected={option.value == selected}>{ &option.name }</option>
                    }) }
                </select>
            </label>
        }
    }
}

fn color(t: &Translator, name: &str, current: Color, props: &ParameterControlProps) -> Html {
    let custom = |done: bool| {
        let on_change = props.on_change.clone();
        move |event: web_sys::Event| {
            if let Some(color) = input_value(&event).and_then(|v| Color::from_hex_str(&v)) {
                on_change.emit((ParameterValue::Color(color), done));
            }
        }
    };
    let oninput = Callback::from({
        let custom = custom(false);
        move |e: yew::InputEvent| custom(e.into())
    });
    let onchange = Callback::from(custom(true));
    html! {
        <div class="swatches" role="group" aria-label={name.to_owned()}>
            { for swatches(t).into_iter().map(|(color, label)| {
                let on = color == current;
                let onclick = {
                    let on_change = props.on_change.clone();
                    Callback::from(move |_| on_change.emit((ParameterValue::Color(color), true)))
                };
                html! {
                    <button type="button" class={if on { "swatch sel" } else { "swatch" }}
                        style={format!("background: {}", color.to_hex_string())}
                        aria-label={label.clone()} title={label} aria-pressed={on.to_string()}
                        {onclick}></button>
                }
            }) }
            <label class="btn custom-color">
                { t.t("color-custom") }
                <input type="color" value={current.to_hex_string()} {oninput} {onchange}
                    aria-label={t.t_args("color-custom-label", &[("name", name.into())])} />
            </label>
        </div>
    }
}

#[yew::function_component(ParameterControl)]
pub fn parameter_control(props: &ParameterControlProps) -> Html {
    let schema = &props.schema;
    let t = use_t();
    let number = props.value.as_ref().and_then(|v| v.number());
    let (display, widget) = match &schema.value {
        ValueSchema::Speed => {
            let speed = number.unwrap_or(1.0);
            let widget = html! {
                <>
                    { slider(&schema.name, (-2.0, 2.0, 0.05), speed_to_raw(speed), raw_to_speed,
                        &props.on_change) }
                    <div class="speed-scale" aria-hidden="true">
                        <span>{ t.t("speed-reverse") }</span><span>{ t.t("speed-paused") }</span>
                        <span>{ t.t("speed-fast") }</span>
                    </div>
                </>
            };
            (format!("{speed:.2}×"), widget)
        }
        ValueSchema::Percentage => {
            let value = number.unwrap_or(1.0);
            (
                format!("{}%", (value * 100.0).round() as i64),
                slider(
                    &schema.name,
                    (0.0, 1.0, 0.01),
                    value,
                    |v| v,
                    &props.on_change,
                ),
            )
        }
        ValueSchema::Number { min, max, step } => {
            let value = number.unwrap_or((min + max) / 2.0);
            (
                format!("{value:.*}", decimals(*step)),
                slider(
                    &schema.name,
                    (*min, *max, *step),
                    value,
                    |v| v,
                    &props.on_change,
                ),
            )
        }
        ValueSchema::Enum { values } => {
            let selected = props
                .value
                .as_ref()
                .and_then(|v| v.enum_option())
                .or_else(|| values.first().map(|o| o.value.as_str()))
                .unwrap_or_default();
            (String::new(), choice(&schema.name, values, selected, props))
        }
        ValueSchema::Color => {
            let current = props
                .value
                .as_ref()
                .and_then(|v| v.color())
                .copied()
                .unwrap_or(Color::rgb(0, 0, 0));
            (
                current.to_hex_string().to_uppercase(),
                color(&t, &schema.name, current, props),
            )
        }
    };

    html! {
        <div class="control">
            <div class="control-head">
                <span class="control-name" aria-hidden="true">{ &schema.name }</span>
                <span class="control-value" aria-hidden="true">{ display }</span>
            </div>
            if let Some(description) = &schema.description {
                <span class="control-desc">{ description }</span>
            }
            { widget }
        </div>
    }
}
