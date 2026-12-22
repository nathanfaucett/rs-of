use server_common::SecurityAddon;
use utoipa::OpenApi;
use utoipa::openapi::{OpenApi as OpenApiDocument, RefOr, Schema, Server};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::RouterState;

use super::openapi::{__path_openapi_json, openapi_json};
use super::routes::active_user::{__path_active_user, active_user};
use super::routes::administration::{
    __path_create_application, __path_create_user, __path_delete_application, __path_delete_user,
    __path_get_application, __path_get_user, __path_list_application_clients,
    __path_list_applications, __path_list_client_keys, __path_list_consents, __path_list_users,
    __path_reset_password, __path_revoke_client_keys, __path_revoke_consent,
    __path_rotate_client_key, __path_set_user_blocked, __path_set_user_mfa,
    __path_update_application, __path_update_user, create_application, create_user,
    delete_application, delete_user, get_application, get_user, list_application_clients,
    list_applications, list_client_keys, list_consents, list_users, reset_password,
    revoke_client_keys, revoke_consent, rotate_client_key, set_user_blocked, set_user_mfa,
    update_application, update_user,
};
use super::routes::health::{__path_health, health};
use super::routes::oauth2::approvals::{
    __path_approve_for_user, __path_is_allowed_for_user, approve_for_user, is_allowed_for_user,
};
use super::routes::oauth2::auth::{
    __path_authorize_json, __path_authorize_query, authorize_json, authorize_query,
};
use super::routes::oauth2::client::{__path_get_client, get_client};
use super::routes::oauth2::device::{
    __path_device_auth, __path_device_verify, device_auth, device_verify,
};
use super::routes::oauth2::introspect::{__path_introspect, introspect};
use super::routes::oauth2::register::{
    __path_delete_register, __path_get_register, __path_put_register, __path_register,
    __path_rotate_client_secret, delete_register, get_register, put_register, register,
    rotate_client_secret,
};
use super::routes::oauth2::revoke::{__path_revoke, revoke};
use super::routes::oauth2::sessions::{__path_sessions_logout, sessions_logout};
use super::routes::oauth2::token::{__path_token, token};
use super::routes::userinfo::{__path_userinfo, userinfo};
use super::routes::version::{__path_version, version};
use super::routes::well_known::{
    __path_jwks, __path_openid_configuration, jwks, openid_configuration,
};

use super::routes::issuer_keys::{__path_rotate_issuer_key, rotate_issuer_key};

#[derive(OpenApi)]
#[openapi(
    info(title = "LIDP IdP API", version = env!("CARGO_PKG_VERSION")),
    modifiers(&SecurityAddon)
)]
pub(crate) struct ApiDoc;

/// Builds the service's health route without requiring its runtime state.
pub fn health_routes<S: Clone + Send + Sync + 'static>(ready: bool) -> OpenApiRouter<S> {
    OpenApiRouter::new()
        .routes(routes!(health))
        .with_state(ready)
}

fn routes() -> OpenApiRouter<RouterState> {
    health_routes(true)
        .routes(routes!(active_user))
        .routes(routes!(rotate_issuer_key))
        .routes(routes!(list_applications))
        .routes(routes!(list_application_clients))
        .routes(routes!(create_application))
        .routes(routes!(get_application))
        .routes(routes!(update_application))
        .routes(routes!(delete_application))
        .routes(routes!(list_users))
        .routes(routes!(create_user))
        .routes(routes!(get_user))
        .routes(routes!(update_user))
        .routes(routes!(delete_user))
        .routes(routes!(reset_password))
        .routes(routes!(set_user_mfa))
        .routes(routes!(set_user_blocked))
        .routes(routes!(list_consents))
        .routes(routes!(revoke_consent))
        .routes(routes!(list_client_keys))
        .routes(routes!(rotate_client_key))
        .routes(routes!(revoke_client_keys))
        .routes(routes!(authorize_json))
        .routes(routes!(authorize_query))
        .routes(routes!(is_allowed_for_user))
        .routes(routes!(approve_for_user))
        .routes(routes!(device_auth))
        .routes(routes!(device_verify))
        .routes(routes!(introspect))
        .routes(routes!(register))
        .routes(routes!(get_register))
        .routes(routes!(get_client))
        .routes(routes!(delete_register))
        .routes(routes!(put_register))
        .routes(routes!(rotate_client_secret))
        .routes(routes!(token))
        .routes(routes!(revoke))
        .routes(routes!(sessions_logout))
        .routes(routes!(version))
        .routes(routes!(jwks))
        .routes(routes!(openid_configuration))
        .routes(routes!(userinfo))
}

/// Builds the complete production API document without provisioning runtime state.
pub fn openapi_document(api_base_uri: &str, prefix: &str) -> OpenApiDocument {
    let prefix = if prefix == "/" { "" } else { prefix };
    let spec_router = OpenApiRouter::with_openapi(ApiDoc::openapi()).merge(routes());

    let mut openapi_spec = spec_router.get_openapi().clone();

    openapi_spec.servers = Some(vec![Server::new(format!("{api_base_uri}{prefix}"))]);

    let mut schemas = Vec::<(String, RefOr<Schema>)>::new();
    let (openapi_json_path, openapi_json_item, openapi_json_types) =
        routes!(@resolve_types openapi_json : schemas);

    openapi_spec.paths.add_path_operation(
        &openapi_json_path,
        openapi_json_types,
        openapi_json_item,
    );

    openapi_spec
}

pub fn openapi_router(router_state: RouterState, prefix: &str) -> OpenApiRouter {
    let openapi_spec = server_common::canonical_openapi("idp", &router_state.api_base_uri, prefix);
    let prefix = if prefix == "/" { "" } else { prefix };
    let runtime_router = if prefix.is_empty() {
        OpenApiRouter::with_openapi(ApiDoc::openapi()).merge(routes().with_state(router_state))
    } else {
        OpenApiRouter::with_openapi(ApiDoc::openapi())
            .nest(prefix, routes().with_state(router_state))
    };

    let openapi_json_routes = OpenApiRouter::new()
        .routes(routes!(openapi_json))
        .with_state(openapi_spec);

    if prefix.is_empty() {
        runtime_router.merge(openapi_json_routes)
    } else {
        runtime_router.nest(prefix, openapi_json_routes)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use utoipa::OpenApi;
    use utoipa_axum::router::OpenApiRouter;

    use super::{ApiDoc, routes};

    #[test]
    fn openapi_document_preserves_full_registered_contract_without_state() {
        let registered = OpenApiRouter::with_openapi(ApiDoc::openapi()).merge(routes());
        let expected = serde_json::to_value(registered.get_openapi())
            .expect("serialize registered IdP document");

        for prefix in ["", "/", "/idp", "/custom/idp"] {
            let document =
                crate::router::openapi_router::openapi_document("https://idp.example", prefix);
            let document = serde_json::to_value(document).expect("serialize IdP document");
            let paths = document["paths"].as_object().expect("complete IdP paths");
            let operations = paths
                .values()
                .flat_map(|item| item.as_object().expect("path item").values())
                .filter_map(|operation| operation["operationId"].as_str())
                .collect::<Vec<_>>();
            assert_eq!(operations.len(), 43, "complete IdP operation inventory");
            assert_eq!(operations.iter().collect::<BTreeSet<_>>().len(), 43);
            for (path, method, model) in [
                ("/applications", "post", "Application"),
                ("/applications/{application_id}", "get", "Application"),
                ("/applications/{application_id}", "put", "Application"),
                ("/clients/{client_id}/keys/rotate", "post", "Key"),
            ] {
                assert_eq!(
                    document["paths"][path][method]["responses"]["200"]["content"]["application/json"]
                        ["schema"]["$ref"],
                    format!("#/components/schemas/{model}")
                );
            }
            for (path, method, model) in [
                ("/applications", "get", "Application"),
                ("/users/{user_id}/consents", "get", "OAuth2UserConsent"),
                ("/clients/{client_id}/keys", "get", "Key"),
            ] {
                let schema = &document["paths"][path][method]["responses"]["200"]["content"]["application/json"]
                    ["schema"];
                assert_eq!(schema["type"], "array");
                assert_eq!(
                    schema["items"]["$ref"],
                    format!("#/components/schemas/{model}")
                );
            }
            for (model, fields) in [
                (
                    "Application",
                    &[
                        "id",
                        "name",
                        "uri",
                        "description",
                        "created_at",
                        "updated_at",
                    ][..],
                ),
                (
                    "OAuth2UserConsent",
                    &[
                        "id",
                        "user_id",
                        "client_id",
                        "redirect_uri",
                        "scope",
                        "created_at",
                        "updated_at",
                    ][..],
                ),
                (
                    "Key",
                    &[
                        "id",
                        "parent_id",
                        "entity_type",
                        "entity_id",
                        "derivation_path",
                        "derivation_index",
                        "name",
                        "hardened",
                        "public_jwk",
                        "revoked_at",
                        "expires_at",
                        "created_at",
                        "updated_at",
                    ][..],
                ),
            ] {
                let properties = document["components"]["schemas"][model]["properties"]
                    .as_object()
                    .expect("complete owner response fields");
                for field in fields {
                    assert!(properties.contains_key(*field), "missing {model}.{field}");
                }
            }
            for (model, field) in [
                ("Application", "description"),
                ("Key", "parent_id"),
                ("Key", "public_jwk"),
                ("Key", "revoked_at"),
                ("Key", "expires_at"),
            ] {
                assert!(
                    document["components"]["schemas"][model]["required"]
                        .as_array()
                        .expect("required response fields")
                        .iter()
                        .any(|required| required.as_str() == Some(field)),
                    "missing required {model}.{field}"
                );
            }
            for model in ["Application", "OAuth2UserConsent", "Key"] {
                for field in ["created_at", "updated_at"] {
                    assert_eq!(
                        document["components"]["schemas"][model]["properties"][field]["type"],
                        "integer"
                    );
                }
            }
            assert!(document["paths"]["/openapi.json"]["get"]["operationId"].is_string());
            assert_eq!(
                document["paths"]["/applications/{application_id}/clients"]["get"]["operationId"],
                "list_application_clients"
            );
            let mut registered_paths = paths.clone();
            registered_paths.remove("/openapi.json");
            assert_eq!(
                serde_json::Value::Object(registered_paths),
                expected["paths"]
            );
            for (name, schema) in expected["components"]["schemas"]
                .as_object()
                .expect("registered schemas")
            {
                assert_eq!(&document["components"]["schemas"][name], schema);
            }
            assert_eq!(
                document["components"]["securitySchemes"],
                expected["components"]["securitySchemes"]
            );
            assert_eq!(document["tags"], expected["tags"]);
            for schema in ["HealthResponse", "VersionResponse"] {
                assert!(
                    document["components"]["schemas"][schema].is_object(),
                    "missing {schema}"
                );
            }
            let prefix = if prefix == "/" { "" } else { prefix };
            assert_eq!(
                document["servers"][0]["url"],
                format!("https://idp.example{prefix}")
            );
        }
    }

    #[test]
    fn excludes_bootstrap_and_replica_signer_routes_and_keeps_issuer_rotation() {
        let document =
            crate::router::openapi_router::openapi_document("https://idp.example", "/idp");
        for path in document.paths.paths.keys() {
            assert!(
                !path.starts_with("/bootstrap") && !path.starts_with("/replica-signers"),
                "bootstrap routes must not be exposed: {path}"
            );
        }
        assert!(
            document.paths.paths.contains_key("/issuer-keys/rotate"),
            "the issuing authority can rotate its key"
        );
    }
}
