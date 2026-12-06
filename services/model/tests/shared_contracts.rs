use of_model::{config::ServerConfig, server::storage::sql::SqlRequest};

#[test]
fn sql_contract_keeps_default_parameters_and_rejects_unknown_fields() {
    let request: SqlRequest =
        serde_json::from_str(r#"{"statements":[{"sql":"SELECT id FROM users"}]}"#)
            .expect("SQL request without parameters");
    assert!(request.statements[0].params.is_empty());
    serde_json::from_str::<SqlRequest>(r#"{"statements":[],"untrustedOption":true}"#)
        .expect_err("SQL requests reject unknown fields");
}

#[test]
fn server_config_preserves_prefix_normalization() {
    let config: ServerConfig =
        serde_json::from_str(r#"{"prefix":"/idp///"}"#).expect("shared server config");
    assert_eq!(config.prefix(), "/idp");
    assert_eq!(ServerConfig::default().prefix(), "");
}

#[cfg(feature = "utoipa")]
#[test]
fn owner_schemas_are_available_from_the_model_crate() {
    use of_model::server::management::permissions::CreatePermissionRequest;
    use of_model::server::storage::resources::EnsureDatabaseRequest;
    use of_model::storage::resource_catalog::ResourceKind;
    use utoipa::PartialSchema;

    let kinds = serde_json::to_value(ResourceKind::schema()).expect("serialize Resource Kind");
    assert_eq!(
        kinds["enum"],
        serde_json::json!(["sql", "kv", "filesystem"])
    );

    for schema in [
        SqlRequest::schema(),
        CreatePermissionRequest::schema(),
        EnsureDatabaseRequest::schema(),
    ] {
        let value = serde_json::to_value(schema).expect("serialize owner schema");
        assert!(value.get("properties").is_some());
    }
}
