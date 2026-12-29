use wasm_bindgen::JsValue;

pub fn js_error(kind: &str, message: &str) -> JsValue {
    let error: JsValue = js_sys::Error::new(message).into();
    js_sys::Reflect::set(&error, &JsValue::from_str("kind"), &JsValue::from_str(kind))
        .expect("a new error accepts the kind property");
    error
}

pub fn facade_error(error: ofdb_kv::Error) -> JsValue {
    use ofdb_kv::{Error, ErrorKind};

    let kind = match &error {
        Error::Timeout => "timeout",
        Error::Storage { kind, .. } => match kind {
            ErrorKind::Capacity => "limit-exceeded",
            ErrorKind::InvalidDocument | ErrorKind::TypeMismatch => "validation",
            ErrorKind::Conflict => "rejected",
            ErrorKind::UnsupportedOperation => "unsupported",
            ErrorKind::CommitFailed | ErrorKind::RollbackFailed | ErrorKind::Storage => "storage",
            ErrorKind::Internal => "internal",
        },
    };
    js_error(kind, &error.to_string())
}
