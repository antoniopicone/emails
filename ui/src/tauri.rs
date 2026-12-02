//! The bridge to the mail engine: Tauri's `invoke` and its events, bound directly.
//!
//! Tauri puts `window.__TAURI_INTERNALS__` into every page it shows. Binding to it here
//! means the interface needs no JavaScript package at all.

use serde::de::DeserializeOwned;
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI_INTERNALS__"], js_name = invoke, catch)]
    async fn tauri_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI_INTERNALS__"], js_name = transformCallback)]
    fn transform_callback(callback: &Closure<dyn FnMut(JsValue)>, once: bool) -> f64;
}

/// Turn a Rust value into the plain JavaScript object Tauri expects: maps become
/// objects, `None` becomes `null` and 64-bit numbers stay numbers.
pub fn to_js<T: Serialize + ?Sized>(value: &T) -> JsValue {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .unwrap_or(JsValue::NULL)
}

/// The engine answers errors with a plain sentence; anything else is reported as such.
pub fn error_text(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| {
            js_sys::Reflect::get(e, &"message".into())
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| crate::i18n::t("Something went wrong."))
}

/// Call a command of the engine.
pub async fn invoke<T: DeserializeOwned>(cmd: &str, args: &impl Serialize) -> Result<T, String> {
    let answer = tauri_invoke(cmd, to_js(args))
        .await
        .map_err(|e| error_text(&e))?;
    serde_wasm_bindgen::from_value(answer).map_err(|e| format!("Unexpected answer from {cmd}: {e}"))
}

/// A command without arguments.
pub async fn call<T: DeserializeOwned>(cmd: &str) -> Result<T, String> {
    invoke(cmd, &serde_json::Map::new()).await
}

/// Run `listener` with the payload of every `event` the engine emits, for as long as
/// the interface lives (the closure is kept on purpose).
pub fn listen<T: DeserializeOwned + 'static>(
    event: &'static str,
    mut listener: impl FnMut(T) + 'static,
) {
    let callback = Closure::<dyn FnMut(JsValue)>::new(move |raw: JsValue| {
        let payload = js_sys::Reflect::get(&raw, &"payload".into()).unwrap_or(JsValue::NULL);
        match serde_wasm_bindgen::from_value::<T>(payload) {
            Ok(value) => listener(value),
            Err(e) => web_sys::console::warn_1(&format!("{event}: {e}").into()),
        }
    });
    let handler = transform_callback(&callback, false);
    callback.forget();
    #[derive(Serialize)]
    struct Target {
        kind: &'static str,
    }
    #[derive(Serialize)]
    struct Listen {
        event: &'static str,
        target: Target,
        handler: f64,
    }
    let args = Listen {
        event,
        target: Target { kind: "Any" },
        handler,
    };
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(e) = invoke::<serde_json::Value>("plugin:event|listen", &args).await {
            web_sys::console::error_1(&format!("Could not listen to {event}: {e}").into());
        }
    });
}
