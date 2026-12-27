use server_common::SecurityAddon;
use utoipa::OpenApi;
use utoipa::openapi::{OpenApi as OpenApiDocument, Paths, RefOr, Schema, Server};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::RouterState;

use super::filesystem_sync::__path_upgrade_file_system_sync;
use super::openapi::{__path_openapi_json, openapi_json};
use super::residency::{__path_get_file_system_residency, __path_put_file_system_residency};
use super::resources::kv::{__path_create_kv, __path_delete_kv, __path_get_kv, __path_list_kv};
use super::resources::sql::{__path_check_sql_changes, __path_execute_sql};
use super::resources::{
    __path_create_database, __path_create_file_system, __path_delete_database,
    __path_delete_file_system, __path_ensure_database, __path_ensure_file_system_by_name,
    __path_get_database, __path_get_database_by_creation_key, __path_get_file_system,
    __path_get_file_system_watermark, __path_list_databases, __path_list_file_systems,
    __path_list_storage_inventory,
};
use super::routes::health::{__path_health, health};
use super::routes::version::{__path_version, version};
use super::selections::{__path_create_selection, __path_delete_selection, __path_list_selections};
use super::storage_socket::__path_upgrade_socket;
use of_model::server::storage::residency::{ResidencyMode, ResourceResidency};
use of_model::server::storage::resources::{
    CreateResourceRequest, ResourceDetail, ResourceSummary, StorageInventoryEntry,
    StorageInventoryResponse,
};

#[derive(OpenApi)]
#[openapi(
    paths(
        create_database,
        ensure_database,
        execute_sql,
        check_sql_changes,
        list_databases,
        list_storage_inventory,
        create_selection,
        list_selections,
        delete_selection,
        get_database,
        get_database_by_creation_key,
        delete_database,
        create_kv,
        list_kv,
        get_kv,
        delete_kv,
        create_file_system,
        ensure_file_system_by_name,
        list_file_systems,
        get_file_system,
        get_file_system_watermark,
        delete_file_system,
        get_file_system_residency,
        put_file_system_residency,
        upgrade_file_system_sync,
        upgrade_socket
    ),
    components(schemas(
        CreateResourceRequest,
        ResourceDetail,
        StorageInventoryEntry,
        of_model::storage::resource_catalog::ResourceKind,
        StorageInventoryResponse,
        ResourceSummary,
        of_model::server::storage::selection::ReplicaReadiness,
        of_model::server::storage::selection::Selection,
        of_model::server::storage::selection::ReplicaReadiness,
        of_model::server::storage::selection::SelectionReadiness,
        of_model::server::storage::selection::SelectionListResponse,
        of_model::server::storage::selection::SelectionReadiness,
        ResidencyMode,
        ResourceResidency
    )),
    info(title = "Storage Server", version = env!("CARGO_PKG_VERSION")),
    modifiers(&SecurityAddon)
)]
pub(crate) struct ApiDoc;

fn api_document() -> OpenApiDocument {
    ApiDoc::openapi().merge_from(super::grants::openapi())
}

/// Builds the service's health route without requiring its runtime state.
pub fn health_routes<S: Clone + Send + Sync + 'static>(ready: bool) -> OpenApiRouter<S> {
    OpenApiRouter::new()
        .routes(routes!(health))
        .with_state(ready)
}

fn routes() -> OpenApiRouter<RouterState> {
    health_routes(true).routes(routes!(version))
}

/// Builds the runtime contract without provisioning runtime state.
/// Appends `prefix` to the server base and strips it from documented paths.
pub fn openapi_document(api_base_uri: &str, prefix: &str) -> OpenApiDocument {
    let prefix = if prefix == "/" { "" } else { prefix };
    let spec_router = OpenApiRouter::with_openapi(api_document()).merge(routes());

    let mut openapi_spec = spec_router.get_openapi().clone();

    openapi_spec.servers = Some(vec![Server::new(format!("{api_base_uri}{prefix}"))]);

    if !prefix.is_empty() {
        let mut paths = Paths::new();
        for (path, item) in openapi_spec.paths.paths {
            let path = path.strip_prefix(prefix).unwrap_or(&path);
            let path = if path.is_empty() { "/" } else { path }.to_owned();
            paths.paths.insert(path, item);
        }
        openapi_spec.paths = paths;
    }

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
        server_common::canonical_openapi("storage", &router_state.api_base_uri, prefix);
    let prefix = if prefix == "/" { "" } else { prefix };
    let runtime_router = if prefix.is_empty() {
        OpenApiRouter::with_openapi(api_document()).merge(routes().with_state(router_state))
    } else {
        OpenApiRouter::with_openapi(api_document()).nest(prefix, routes().with_state(router_state))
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
    use utoipa_axum::router::OpenApiRouter;

    use super::{RouterState, api_document, routes};

    #[test]
    fn openapi_document_preserves_runtime_contract_without_state() {
        let registered = OpenApiRouter::with_openapi(api_document()).merge(routes());
        let original = serde_json::to_value(registered.get_openapi()).expect("Storage contract");
        for prefix in ["", "/", "/storage", "/custom/storage"] {
            let base = "https://node.example/custom/storage";
            let document = serde_json::to_value(super::openapi_document(base, prefix))
                .expect("state-free Storage contract");
            let prefix = if prefix == "/" { "" } else { prefix };
            assert_eq!(document["servers"][0]["url"], format!("{base}{prefix}"));
            assert_eq!(document["components"], original["components"]);
            for (path, operation) in original["paths"].as_object().expect("Storage paths") {
                let relative = if prefix.is_empty() {
                    path.as_str()
                } else {
                    path.strip_prefix(prefix).unwrap_or(path)
                };
                let relative = if relative.is_empty() { "/" } else { relative };
                assert_eq!(document["paths"][relative], *operation, "{path}");
            }
            let paths = document["paths"].as_object().expect("owner-relative paths");
            assert_eq!(
                paths.len(),
                original["paths"].as_object().expect("Storage paths").len() + 1
            );
            for path in ["/health", "/version", "/openapi.json"] {
                assert!(paths.contains_key(path), "missing {path}");
            }
        }
    }

    #[tokio::test]
    async fn standalone_runtime_openapi_retains_storage_paths_and_server_base() {
        use axum::body::Body;
        use axum::body::to_bytes;
        use axum::http::Request;
        use axum::http::StatusCode;
        use tower::ServiceExt;

        let base = "https://standalone.example";
        let (router, _) = super::openapi_router(
            RouterState::new(base, iroh::SecretKey::generate().public().to_string()),
            "",
        )
        .split_for_parts();
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/openapi.json")
                    .body(Body::empty())
                    .expect("standalone document request"),
            )
            .await
            .expect("standalone document response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("document body");
        let document: serde_json::Value = serde_json::from_slice(&body).expect("document JSON");
        assert_eq!(document["servers"][0]["url"], base);
        let mut expected: serde_json::Value =
            serde_json::from_str(include_str!("../../../../openapi/storage.json"))
                .expect("exported Storage contract");
        expected["servers"] = serde_json::json!([{ "url": base }]);
        assert_eq!(
            document, expected,
            "runtime Storage contract matches export"
        );
        assert!(document["paths"]["/databases"].is_object());
        assert!(document["paths"]["/filesystems"].is_object());
        assert!(document["paths"]["/"].is_object());
        assert!(document["paths"]["/storage/databases"].is_null());
    }

    #[test]
    fn catalog_documents_one_http_operation_per_goal() {
        let document = serde_json::to_value(api_document()).expect("Storage contract");
        let paths = &document["paths"];
        for collection in ["/storage/databases", "/storage/kv", "/storage/filesystems"] {
            assert!(paths[collection]["post"].is_object(), "{collection}");
        }
        for ensure in ["/storage/databases/ensure", "/storage/filesystems/by-name"] {
            assert!(paths[ensure]["put"].is_object(), "{ensure}");
            assert!(paths[ensure]["post"].is_null(), "{ensure}");
        }
        assert!(paths["/storage/kv/create"].is_null());
    }

    #[test]
    fn documents_storage_routes() {
        let document = api_document();
        for path in [
            "/storage/databases",
            "/storage/databases/ensure",
            "/storage/databases/changes",
            "/storage/databases/{database_id}",
            "/storage/catalog/resources",
            "/storage/grants/{kind}",
            "/storage/grants/{kind}/{resource_id}",
            "/storage/grants/{kind}/{resource_id}/claim",
            "/storage/grants/{kind}/{resource_id}/members/{member_subject}",
            "/storage/selections",
            "/storage/selections/{device_id}/{user_id}/{application_id}/{resource_kind}/{resource_id}",
            "/storage/kv",
            "/storage/kv/{id}",
            "/storage/filesystems",
            "/storage/filesystems/by-name",
            "/storage/filesystems/{filesystem_id}",
            "/storage/filesystems/{filesystem_id}/residency",
            "/storage/filesystems/{filesystem_id}/sync",
            "/storage",
        ] {
            assert!(document.paths.paths.contains_key(path), "missing {path}");
        }
        assert!(
            !document.paths.paths.contains_key("/storage/sql-selections"),
            "obsolete SQL-specific Selection route remains"
        );
    }
}
