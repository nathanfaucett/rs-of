use wasm_bindgen::JsValue;

pub fn js_error(kind: &str, message: &str) -> JsValue {
    let error: JsValue = js_sys::Error::new(message).into();
    js_sys::Reflect::set(&error, &JsValue::from_str("kind"), &JsValue::from_str(kind))
        .expect("a new error accepts the kind property");
    error
}

pub fn query_kind(kind: ofdb_sql::ErrorKind) -> &'static str {
    use ofdb_sql::ErrorKind;

    match kind {
        ErrorKind::Validation => "validation",
        ErrorKind::Rejected => "rejected",
        ErrorKind::Unsupported => "unsupported",
        ErrorKind::Storage => "storage",
        ErrorKind::Internal => "internal",
        ErrorKind::Transport => "transport",
        ErrorKind::Protocol => "protocol",
        ErrorKind::Timeout => "timeout",
        ErrorKind::LimitExceeded => "limit-exceeded",
        ErrorKind::Conflict => "conflict",
    }
}

pub fn facade_error(error: ofdb_sql::Error) -> JsValue {
    js_error(query_kind(error.kind), &error.message)
}
