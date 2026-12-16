//! The commands of the native core, as the web view calls them. Everything crosses as JSON: the
//! arguments are serialized with serde_json and parsed by the browser, so that they are what
//! Tauri expects (`serde-wasm-bindgen` would make maps of structs, for example).

use js_sys::{Function, Object, Reflect, Uint8Array};
use rustmas_configurator_app_bridge::CaptureMessage;
use serde::de::DeserializeOwned;
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    async fn invoke_js(command: &str, args: JsValue, options: JsValue) -> Result<JsValue, JsValue>;

    /// `window.__TAURI__.core.Channel`.
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = Channel)]
    pub type Channel;

    #[wasm_bindgen(constructor, js_namespace = ["window", "__TAURI__", "core"], js_class = "Channel")]
    pub fn new() -> Channel;

    #[wasm_bindgen(method, setter, js_name = onmessage)]
    fn set_onmessage(this: &Channel, handler: &Function);
}

fn from_json<T: DeserializeOwned>(value: &JsValue) -> Result<T, String> {
    let text = js_sys::JSON::stringify(value)
        .map_err(|e| format!("{e:?}"))?
        .as_string()
        .ok_or("the answer is not JSON")?;
    serde_json::from_str(&text).map_err(|e| format!("unexpected answer: {e}"))
}

/// What a failed command says: the string of the core.
fn error_text(error: JsValue) -> String {
    error
        .as_string()
        .or_else(|| {
            Reflect::get(&error, &"message".into())
                .ok()
                .and_then(|message| message.as_string())
        })
        .unwrap_or_else(|| format!("{error:?}"))
}

fn arguments(args: &serde_json::Value) -> Result<Object, String> {
    let text = serde_json::to_string(args).map_err(|e| e.to_string())?;
    let parsed = js_sys::JSON::parse(&text).map_err(|e| format!("{e:?}"))?;
    Ok(parsed.unchecked_into())
}

/// Calls a command. `args` is an object with the names of the arguments in the camel case Tauri
/// expects.
pub async fn call<T: DeserializeOwned>(
    command: &str,
    args: serde_json::Value,
) -> Result<T, String> {
    let answer = invoke_js(command, arguments(&args)?.into(), JsValue::UNDEFINED)
        .await
        .map_err(error_text)?;
    from_json(&answer)
}

/// Calls a command which takes a channel as the argument `name`.
pub async fn call_with_channel<T: DeserializeOwned>(
    command: &str,
    args: serde_json::Value,
    name: &str,
    channel: &Channel,
) -> Result<T, String> {
    let object = arguments(&args)?;
    Reflect::set(&object, &name.into(), channel).map_err(|e| format!("{e:?}"))?;
    let answer = invoke_js(command, object.into(), JsValue::UNDEFINED)
        .await
        .map_err(error_text)?;
    from_json(&answer)
}

/// Calls a command which answers with raw bytes.
pub async fn call_bytes(command: &str, args: serde_json::Value) -> Result<Vec<u8>, String> {
    let answer = invoke_js(command, arguments(&args)?.into(), JsValue::UNDEFINED)
        .await
        .map_err(error_text)?;
    if let Some(buffer) = answer.dyn_ref::<js_sys::ArrayBuffer>() {
        return Ok(Uint8Array::new(buffer).to_vec());
    }
    if let Some(array) = answer.dyn_ref::<Uint8Array>() {
        return Ok(array.to_vec());
    }
    Err("the answer is not bytes".to_owned())
}

/// Sends raw bytes with headers, to `capture_picture`.
pub async fn send_bytes(
    command: &str,
    bytes: &[u8],
    headers: &[(&str, String)],
) -> Result<bool, String> {
    let options = Object::new();
    let header_object = Object::new();
    for (name, value) in headers {
        Reflect::set(&header_object, &(*name).into(), &value.into())
            .map_err(|e| format!("{e:?}"))?;
    }
    Reflect::set(&options, &"headers".into(), &header_object).map_err(|e| format!("{e:?}"))?;
    let answer = invoke_js(command, Uint8Array::from(bytes).into(), options.into())
        .await
        .map_err(error_text)?;
    from_json(&answer)
}

/// A channel for a capture. The closure is kept alive by the channel's handler, which lives as
/// long as the page.
pub fn capture_channel(mut on_message: impl FnMut(CaptureMessage) + 'static) -> Channel {
    let channel = Channel::new();
    let handler = Closure::<dyn FnMut(JsValue)>::new(move |value: JsValue| {
        // Some versions wrap the payload, as `{ message, index }`.
        let payload = Reflect::get(&value, &"message".into())
            .ok()
            .filter(|message| !message.is_undefined())
            .unwrap_or(value);
        match from_json::<CaptureMessage>(&payload) {
            Ok(message) => on_message(message),
            Err(error) => web_sys::console::error_1(&error.into()),
        }
    });
    channel.set_onmessage(handler.as_ref().unchecked_ref());
    handler.forget();
    channel
}
