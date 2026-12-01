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

fn transport_error(operation: &str, error: &JsValue) -> String {
    if operation.starts_with("transport ") {
        js_error_message(error)
    } else {
        format!("{error:?}")
    }
}

pub(crate) async fn send_bytes(
    transport: &JsValue,
    bytes: &[u8],
    operation: &str,
) -> Result<(), JsSqlHistoryTransportError> {
    let send = js_sys::Reflect::get(transport, &"send".into())
        .map_err(|_| JsSqlHistoryTransportError::new("transport has no send method".into()))?;
    let send: js_sys::Function = send
        .dyn_into()
        .map_err(|_| JsSqlHistoryTransportError::new("send is not a function".into()))?;
    let array = js_sys::Uint8Array::from(bytes);
    let promise = send.call1(transport, &array).map_err(|e| {
        JsSqlHistoryTransportError::new(format!(
            "{operation} call failed: {}",
            transport_error(operation, &e)
        ))
    })?;
    let promise: js_sys::Promise = promise.dyn_into().map_err(|_| {
        JsSqlHistoryTransportError::new(format!("{operation} did not return a Promise"))
    })?;
    JsFuture::from(promise).await.map_err(|e| {
        JsSqlHistoryTransportError::new(format!(
            "{operation} failed: {}",
            transport_error(operation, &e)
        ))
    })?;
    Ok(())
}

pub(crate) async fn receive_bytes(
    transport: &JsValue,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>, JsSqlHistoryTransportError> {
    let receive = js_sys::Reflect::get(transport, &"receive".into())
        .map_err(|_| JsSqlHistoryTransportError::new("transport has no receive method".into()))?;
    let receive: js_sys::Function = receive
        .dyn_into()
        .map_err(|_| JsSqlHistoryTransportError::new("receive is not a function".into()))?;
    let promise = receive
        .call0(transport)
        .map_err(|e| JsSqlHistoryTransportError::new(format!("receive call failed: {:?}", e)))?;
    let promise: js_sys::Promise = promise
        .dyn_into()
        .map_err(|_| JsSqlHistoryTransportError::new("receive did not return a Promise".into()))?;
    let result = JsFuture::from(promise)
        .await
        .map_err(|e| JsSqlHistoryTransportError::new(format!("receive failed: {:?}", e)))?;
    if max_bytes.is_some() && !result.is_instance_of::<js_sys::Uint8Array>() {
        return Err(JsSqlHistoryTransportError::new(
            "received SQL history frame must be a Uint8Array".into(),
        ));
    }
    let array = js_sys::Uint8Array::from(result);
    if let Some(max_bytes) = max_bytes
        && array.length() > max_bytes as u32
    {
        return Err(JsSqlHistoryTransportError::new(format!(
            "received SQL history frame exceeds {max_bytes} bytes"
        )));
    }
    let mut bytes = vec![0u8; array.length() as usize];
    array.copy_to(&mut bytes);
    Ok(bytes)
}
