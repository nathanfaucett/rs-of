use std::ffi::{CStr, CString};

#[test]
fn only_selected_login_is_released() {
    let query = |selection: Option<CString>| unsafe {
        let output = crate::provider_query(
            c"../autofill/tests/vault.json".as_ptr(),
            c"test master".as_ptr(),
            c"https://example.org".as_ptr(),
            selection
                .as_ref()
                .map_or(std::ptr::null(), |id| id.as_ptr()),
        );
        if output.is_null() {
            return None;
        }
        let result = serde_json::from_slice::<serde_json::Value>(CStr::from_ptr(output).to_bytes())
            .expect("provider JSON");
        crate::provider_free(output);
        Some(result)
    };
    let list = query(None).expect("unlock");
    assert_eq!(list[0]["username"], "alice");
    assert!(list[0].get("password").is_none());
    assert!(query(Some(c"invalid".into())).is_none());
    let id = CString::new(list[0]["selection"].as_str().expect("selection")).expect("token");
    assert_eq!(
        query(Some(id)).expect("credential")["password"],
        "test secret"
    );
}
