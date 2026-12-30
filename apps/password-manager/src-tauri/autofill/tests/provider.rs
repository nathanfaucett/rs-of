use autofill::query;
use serde_json::Value;
use std::path::Path;

#[test]
fn app_login_requires_unlock_and_selection() {
    let path = Path::new("tests/vault.json");
    let origin = "https://example.org";
    let choices = query(path, "test master", origin, None).expect("unlock");
    assert!(!choices.contains("test secret"));
    let list: Value = serde_json::from_str(&choices).expect("choices");
    assert_eq!(list[0]["username"], "alice");
    let selection = list[0]["selection"].as_str();
    let result = query(path, "test master", origin, selection).expect("fill");
    assert_eq!(
        serde_json::from_str::<Value>(&result).expect("credential")["password"],
        "test secret"
    );
}

#[test]
fn rejects_wrong_password_unrelated_site_and_stale_selection() {
    let path = Path::new("tests/vault.json");
    let origin = "https://example.org";
    assert!(query(path, "wrong", origin, None).is_none());
    assert_eq!(
        query(path, "test master", "https://example.org.invalid", None).as_deref(),
        Some("[]")
    );
    assert!(
        query(
            path,
            "test master",
            origin,
            Some("old:0:https://example.org")
        )
        .is_none()
    );
}
