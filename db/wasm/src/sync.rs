use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(typescript_custom_section)]
const TS_SYNC_TRANSPORT: &'static str = r#"
export interface SqlSyncTransport {
  send(data: Uint8Array): Promise<unknown>;
  receive(): Promise<Uint8Array>;
}
"#;

/// Transport error for the current SQL history binding.
#[wasm_bindgen]
pub struct JsSqlHistoryTransportError {
    message: String,
}

#[wasm_bindgen]
impl JsSqlHistoryTransportError {
    #[wasm_bindgen(constructor)]
    pub fn new(message: String) -> Self {
        Self { message }
    }

    #[wasm_bindgen(getter)]
    pub fn message(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for JsSqlHistoryTransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::fmt::Debug for JsSqlHistoryTransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JsSqlHistoryTransportError({})", self.message)
    }
}

impl std::error::Error for JsSqlHistoryTransportError {}

/// Caller-supplied transport for SQL history v7 byte frames.
#[wasm_bindgen]
pub struct JsSqlSyncTransport {
    inner: JsValue,
}

#[wasm_bindgen]
impl JsSqlSyncTransport {
    #[allow(unused)]
    #[wasm_bindgen(constructor)]
    #[wasm_bindgen(typescript_type = "SqlSyncTransport")]
    pub fn new(transport: JsValue) -> Self {
        Self { inner: transport }
    }

    pub(crate) fn js_value(&self) -> &JsValue {
        &self.inner
    }
}

fn js_error_message(value: &JsValue) -> String {
    value.as_string().unwrap_or_else(|| {
        js_sys::Reflect::get(value, &JsValue::from_str("message"))
            .ok()
            .and_then(|message| message.as_string())
            .unwrap_or_else(|| format!("{value:?}"))
    })
}

pub fn check_active(check: Option<&js_sys::Function>) -> bool {
    check.is_none_or(|check| {
        check
            .call0(&JsValue::UNDEFINED)
            .ok()
            .and_then(|value| value.as_bool())
            == Some(true)
    })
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

pub async fn receive_bytes(
    transport: &JsValue,
    protocol: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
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
    let array: js_sys::Uint8Array = result
        .dyn_into()
        .map_err(|_| format!("received {protocol} history frame must be a Uint8Array"))?;
    if array.length() as usize > max_bytes {
        return Err(format!(
            "received {protocol} history frame exceeds {max_bytes} bytes"
        ));
    }
    Ok(array.to_vec())
}
