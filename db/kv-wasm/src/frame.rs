use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

fn js_error_message(value: &JsValue) -> String {
    value.as_string().unwrap_or_else(|| {
        js_sys::Reflect::get(value, &JsValue::from_str("message"))
            .ok()
            .and_then(|message| message.as_string())
            .unwrap_or_else(|| format!("{value:?}"))
    })
}

pub fn check_active(check: &js_sys::Function) -> bool {
    check
        .call0(&JsValue::UNDEFINED)
        .ok()
        .and_then(|value| value.as_bool())
        == Some(true)
}

pub async fn send_bytes(transport: &JsValue, bytes: &[u8]) -> Result<(), String> {
    let send = js_sys::Reflect::get(transport, &"send".into())
        .map_err(|_| "transport has no send method")?;
    let send: js_sys::Function = send.dyn_into().map_err(|_| "send is not a function")?;
    let promise = send
        .call1(transport, &js_sys::Uint8Array::from(bytes))
        .map_err(|error| format!("transport send call failed: {}", js_error_message(&error)))?;
    let promise: js_sys::Promise = promise
        .dyn_into()
        .map_err(|_| "send did not return a Promise")?;
    JsFuture::from(promise)
        .await
        .map_err(|error| format!("transport send failed: {}", js_error_message(&error)))?;
    Ok(())
}

pub struct FrameError {
    pub kind: &'static str,
    message: String,
}

impl FrameError {
    pub fn new(kind: &'static str, message: String) -> Self {
        Self { kind, message }
    }
}

impl From<String> for FrameError {
    fn from(message: String) -> Self {
        Self::new("transport", message)
    }
}

impl From<&str> for FrameError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl core::fmt::Display for FrameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

pub async fn receive_bytes(
    transport: &JsValue,
    protocol: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, FrameError> {
    let receive = js_sys::Reflect::get(transport, &"receive".into())
        .map_err(|_| "transport has no receive method")?;
    let receive: js_sys::Function = receive
        .dyn_into()
        .map_err(|_| "receive is not a function")?;
    let promise = receive
        .call0(transport)
        .map_err(|error| format!("receive call failed: {error:?}"))?;
    let promise: js_sys::Promise = promise
        .dyn_into()
        .map_err(|_| "receive did not return a Promise")?;
    let result = JsFuture::from(promise)
        .await
        .map_err(|error| format!("receive failed: {error:?}"))?;
    let array: js_sys::Uint8Array = result.dyn_into().map_err(|_| {
        FrameError::new(
            "protocol",
            format!("received {protocol} history frame must be a Uint8Array"),
        )
    })?;
    if array.length() as usize > max_bytes {
        return Err(FrameError::new(
            "limit-exceeded",
            format!("received {protocol} history frame exceeds {max_bytes} bytes"),
        ));
    }
    Ok(array.to_vec())
}
