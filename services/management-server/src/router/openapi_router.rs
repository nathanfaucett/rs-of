#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in router construction"
)]
use server_common::SecurityAddon;
use utoipa::OpenApi;
use utoipa::openapi::{OpenApi as OpenApiDocument, RefOr, Schema, Server};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::RouterState;

use super::openapi::{__path_openapi_json, openapi_json};

use super::routes::health::{__path_health, health};
use super::routes::permission_evaluation::{__path_evaluate_permission, evaluate_permission};
use super::routes::permissions::{
    __path_assign_permission_to_role, __path_create_permission, __path_delete_permission,
    __path_list_permissions, __path_list_role_permissions, __path_revoke_permission_from_role,
    assign_permission_to_role, create_permission, delete_permission, list_permissions,
    list_role_permissions, revoke_permission_from_role,
};
use super::routes::roles::{
    __path_assign_role_to_user, __path_create_role, __path_delete_role, __path_list_roles,
    __path_list_user_roles, __path_revoke_role_from_user, __path_update_role, assign_role_to_user,
    create_role, delete_role, list_roles, list_user_roles, revoke_role_from_user, update_role,
};

use super::routes::users::{
    __path_list_user_roles_across_applications, list_user_roles_across_applications,
};
use super::routes::version::{__path_version, version};

#[derive(OpenApi)]
#[openapi(
    info(title = "LIDP Management API", version = env!("CARGO_PKG_VERSION")),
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
        .routes(routes!(version))
        .routes(routes!(list_user_roles_across_applications))
        .routes(routes!(evaluate_permission))
        .routes(routes!(list_roles))
        .routes(routes!(create_role))
        .routes(routes!(update_role))
        .routes(routes!(delete_role))
        .routes(routes!(list_user_roles))
        .routes(routes!(assign_role_to_user))
        .routes(routes!(revoke_role_from_user))
        .routes(routes!(list_permissions))
        .routes(routes!(create_permission))
        .routes(routes!(delete_permission))
        .routes(routes!(list_role_permissions))
        .routes(routes!(assign_permission_to_role))
        .routes(routes!(revoke_permission_from_role))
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
    let openapi_spec =
        server_common::canonical_openapi("management", &router_state.api_base_uri, prefix);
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
            .expect("serialize registered Management document");

        for prefix in ["", "/", "/management", "/custom/management"] {
            let document = crate::router::openapi_router::openapi_document(
                "https://management.example",
                prefix,
            );
            let document = serde_json::to_value(document).expect("serialize Management document");
            let paths = document["paths"]
                .as_object()
                .expect("complete Management paths");
            let operations = paths
                .values()
                .flat_map(|item| item.as_object().expect("path item").values())
                .filter_map(|operation| operation["operationId"].as_str())
                .collect::<Vec<_>>();
            assert_eq!(
                operations.len(),
                18,
                "complete Management operation inventory"
            );
            assert_eq!(operations.iter().collect::<BTreeSet<_>>().len(), 18);
            assert!(
                !paths.contains_key("/upgrades/storage-catalog"),
                "one-time catalog policy upgrade route must not be exposed"
            );
            assert!(document["paths"]["/openapi.json"]["get"]["operationId"].is_string());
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
                format!("https://management.example{prefix}")
            );
        }
    }
}
