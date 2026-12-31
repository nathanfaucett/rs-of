use wasm_bindgen::prelude::*;

#[cfg(feature = "sync")]
pub use crate::frame::{check_active, receive_bytes, send_bytes};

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
    kind: &'static str,
}

#[wasm_bindgen]
impl JsSqlHistoryTransportError {
    #[wasm_bindgen(constructor)]
    pub fn new(message: String) -> Self {
        Self::classified("transport", message)
    }

    #[wasm_bindgen(getter)]
    pub fn message(&self) -> String {
        self.message.clone()
    }
}

impl JsSqlHistoryTransportError {
    pub fn classified(kind: &'static str, message: String) -> Self {
        Self { message, kind }
    }

    pub fn kind(&self) -> &'static str {
        self.kind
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

/// Caller-supplied transport for SQL history v10 byte frames.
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
