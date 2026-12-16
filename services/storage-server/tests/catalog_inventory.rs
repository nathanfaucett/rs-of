#![cfg(feature = "network")]
#![allow(
    clippy::absolute_paths,
    reason = "Test code uses std and external crates directly"
)]
#![allow(
    clippy::too_many_lines,
    reason = "Integration tests are single scenarios"
)]
#![allow(
    clippy::clone_on_ref_ptr,
    reason = "Explicit clones in tests clarify ownership"
)]

use std::{collections::HashMap, env, fs, sync::Arc};

use axum::{body::Body, http::Request};
use db::adapters::EmbeddedDatabase;
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo, provision_initial_operator, up},
};
use of_model::{
    contract::{
        authorization_details::{
            AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
        },
        principal_type::PrincipalType,
        standard_claims::StandardClaims,
        token_type::TokenType,
        token_use::TokenUse,
    },
    id::Id,
    idp::contract::introspection_response::IntrospectionResponse,
    storage::{namespace::StorageNamespace, resource_catalog::ResourceKind},
};
use ofdb_kv::Database as KvDatabase;
use serde_json::Value;
use storage_server::{IdpClient, RouterState, resource_router};
use storage_service::{
    GrantState, MemberRole, ResourceGrant, database_runtime::DatabaseRuntime,
    scoped_file_system::ScopedFileSystemRuntime,
};
use tower::ServiceExt;

#[derive(Clone)]
struct Namespace {
    user: String,
    application: Id,
}

impl StorageNamespace for Namespace {
    fn user_sub(&self) -> &str {
        &self.user
    }

    fn application_id(&self) -> Id {
        self.application
    }
}

fn management_identity(user: Id, application: Id, audience: &str) -> IntrospectionResponse {
    IntrospectionResponse {
        claims: StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 0,
            nbf: 0,
            iss: "https://idp.example".into(),
            aud: audience.into(),
            client_id: "management-browser".into(),
            sub: user.to_string(),
            principal_type: PrincipalType::User,
            resource: None,
            authorization_details: None,
            scope: vec![],
        },
        application_id: application.to_string(),
    }
}

#[tokio::test]
async fn management_inventory_is_pair_scoped_paginated_and_metadata_only() {
    let root = env::temp_dir().join(format!("storage-catalog-inventory-{}", Id::now_v7()));
    let embedded = EmbeddedDatabase::open(&root)
        .await
        .expect("embedded database");
    let client = embedded.database.client();
    up(&client).await.expect("Management policy schema");

    let administrator = Id::now_v7();
    let management_application = Id::now_v7();
    let application_a = Id::now_v7();
    let application_b = Id::now_v7();
    let other_user = Id::now_v7();
    provision_initial_operator(&client, administrator, management_application)
        .await
        .expect("Management administrator policy");

    let replica_root = root.join("replicas");
    std::fs::create_dir(&replica_root).expect("test Replica root");
    let databases = DatabaseRuntime::with_shared_control(
        embedded.storage.clone(),
        client.clone(),
        replica_root.clone(),
    )
    .expect("Storage database catalog");
    let endpoint = iroh::SecretKey::generate().public();
    let file_systems =
        ScopedFileSystemRuntime::with_shared(embedded.storage.clone(), &replica_root, endpoint)
            .expect("Storage filesystem catalog");
    let selected = Namespace {
        user: administrator.to_string(),
        application: application_a,
    };
    let other_application = Namespace {
        user: administrator.to_string(),
        application: application_b,
    };
    let other_subject = Namespace {
        user: other_user.to_string(),
        application: application_a,
    };
    databases
        .create(&selected, Some("First".into()))
        .expect("first selected database");
    let (kv_database, _) = databases
        .create_kv(&selected, Some("Independent KV".into()))
        .expect("KV Resource");
    databases
        .create(&selected, None)
        .expect("unnamed selected SQL Resource");
    databases
        .open_selected(
            &selected,
            of_model::storage::database_resource::DatabaseId::now_v7(),
        )
        .expect("project selected SQL Resource")
        .expect("SQL database");
    databases
        .create(&other_application, Some("Other application".into()))
        .expect("other application database");
    let (shared, _) = databases
        .create(&other_subject, Some("Other User".into()))
        .expect("other User database");
    file_systems
        .create_resource(&selected, Some("Selected files".into()))
        .await
        .expect("selected filesystem");
    file_systems
        .create_resource(&other_application, Some("Other application files".into()))
        .await
        .expect("other application filesystem");
    let shared_fs = file_systems
        .create_resource(&other_subject, Some("Other User files".into()))
        .await
        .expect("other User filesystem");

    let (shared_kv, _) = databases
        .create_kv(&other_subject, Some("Shared KV".into()))
        .expect("shared KV");

    let management = ManagementService::new(
        DbPermissionRepo::new(client.clone()),
        DbRoleRepo::new(client.clone()),
    );
    let valid = management_identity(
        administrator,
        management_application,
        management_service::MANAGEMENT_APPLICATION_URI,
    );
    let wrong_audience =
        management_identity(administrator, management_application, "storage:databases");
    let unassigned = management_identity(
        other_user,
        management_application,
        management_service::MANAGEMENT_APPLICATION_URI,
    );
    let mut identities = HashMap::from([
        ("management".to_owned(), valid),
        ("wrong-audience".to_owned(), wrong_audience),
        ("unassigned".to_owned(), unassigned),
    ]);
    let list_cases = [
        (ResourceKind::Sql, "databases", shared.id, "Other User", 3),
        (ResourceKind::Kv, "kv", shared_kv.id, "Shared KV", 1),
        (
            ResourceKind::FileSystem,
            "filesystems",
            shared_fs.id.as_uuid(),
            "Other User files",
            1,
        ),
    ];
    for (kind, route, _, _, _) in list_cases {
        let audience = kind.storage_audience();
        let mut identity = management_identity(administrator, application_a, audience);
        identity.claims.resource = Some(audience.into());
        identity.claims.authorization_details = Some(vec![AuthorizationDetail::Storage(
            StorageAuthorizationDetail {
                actions: vec![StorageAuthorizationAction::Read],
            },
        )]);
        identities.insert(route.to_owned(), identity);
    }
    let idp = IdpClient::local(move |token| {
        let result = identities
            .get(&token)
            .cloned()
            .ok_or(storage_server::IdpIntrospectionError::InvalidToken);
        async move { result }
    });
    let state = RouterState::new("https://storage.example", endpoint.to_string())
        .with_idp_client(idp)
        .with_management_policy(management, management_application);
    let databases = Arc::new(databases);
    let app = resource_router(state, Some(databases.clone()), Some(Arc::new(file_systems)));
    let request = |path: String, token: Option<&str>| {
        let mut builder = Request::builder().method("GET").uri(path);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        builder.body(Body::empty()).expect("inventory request")
    };
    let pair = format!("userId={administrator}&applicationId={application_a}");
    let first = app
        .clone()
        .oneshot(request(
            format!("/storage/catalog/resources?{pair}&limit=3"),
            Some("management"),
        ))
        .await
        .expect("first inventory page");
    assert_eq!(first.status(), axum::http::StatusCode::OK);
    let first: Value = serde_json::from_slice(
        &axum::body::to_bytes(first.into_body(), 4096)
            .await
            .expect("first page body"),
    )
    .expect("first page JSON");
    assert_eq!(first["items"].as_array().expect("items").len(), 3);
    assert_eq!(first["hasMore"], true);

    let second = app
        .clone()
        .oneshot(request(
            format!("/storage/catalog/resources?{pair}&offset=3&limit=3"),
            Some("management"),
        ))
        .await
        .expect("second inventory page");
    assert_eq!(second.status(), axum::http::StatusCode::OK);
    let second: Value = serde_json::from_slice(
        &axum::body::to_bytes(second.into_body(), 4096)
            .await
            .expect("second page body"),
    )
    .expect("second page JSON");
    assert_eq!(second["items"].as_array().expect("items").len(), 2);
    let selected_items = first["items"]
        .as_array()
        .expect("first items")
        .iter()
        .chain(second["items"].as_array().expect("second items"))
        .collect::<Vec<_>>();
    assert_eq!(selected_items.len(), 5);
    assert_eq!(
        selected_items
            .iter()
            .filter(|item| item["type"] == "sql")
            .count(),
        3
    );
    assert_eq!(
        selected_items
            .iter()
            .filter(|item| item["type"] == "filesystem")
            .count(),
        1
    );
    assert!(selected_items.iter().any(|item| item["name"].is_null()));
    assert_eq!(
        selected_items
            .iter()
            .filter(|item| item["type"] == "kv")
            .count(),
        1
    );
    assert!(
        selected_items
            .iter()
            .any(|item| item["id"] == kv_database.id.to_string()
                && item["name"] == "Independent KV"
                && item["type"] == "kv")
    );
    assert!(
        selected_items
            .iter()
            .all(|item| item.get("capabilities").is_none() && item.get("kvStatus").is_none())
    );
    assert_eq!(second["hasMore"], false);

    for (user, application) in [(administrator, application_b), (other_user, application_a)] {
        let response = app
            .clone()
            .oneshot(request(
                format!("/storage/catalog/resources?userId={user}&applicationId={application}"),
                Some("management"),
            ))
            .await
            .expect("isolated pair response");
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 4096)
                .await
                .expect("isolated pair body"),
        )
        .expect("isolated pair JSON");
        let items = body["items"].as_array().expect("items");
        assert_eq!(items.len(), if user == other_user { 3 } else { 2 });
        let expected_name = if application == application_b {
            "Other application"
        } else {
            "Other User"
        };
        assert!(items.iter().any(|item| item["name"] == expected_name));
        assert!(items.iter().any(|item| item["type"] == "filesystem"));
    }

    let grants = databases.catalog().grants();
    grants
        .put(
            application_a,
            ResourceKind::Sql,
            shared.id,
            &ResourceGrant {
                member_subject: selected.user.clone(),
                role: MemberRole::ReadOnly,
                public_key: vec![1],
                wrapped_key: vec![1],
                state: GrantState::Ready,
            },
        )
        .expect("share SQL Resource");
    for shared_count in [1, 0] {
        let response = app
            .clone()
            .oneshot(request(
                format!("/storage/catalog/resources?{pair}"),
                Some("management"),
            ))
            .await
            .expect("inventory response");
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 4096)
                .await
                .expect("inventory body"),
        )
        .expect("inventory JSON");
        let items = body["items"].as_array().expect("inventory items");
        assert_eq!(items.len(), 5 + shared_count);
        if shared_count == 1 {
            assert!(items.contains(&serde_json::json!({
                "id": shared.id.to_string(), "name": "Other User", "type": "sql",
                "ownerSubject": other_user.to_string(), "memberRole": "read-only"
            })));
        }
        assert!(items.contains(&serde_json::json!({
            "id": kv_database.id.to_string(), "name": "Independent KV", "type": "kv"
        })));
        grants
            .remove(application_a, ResourceKind::Sql, shared.id, &selected.user)
            .expect("revoke grant");
    }

    for (kind, route, id, name, own_count) in list_cases {
        grants
            .put(
                application_a,
                kind,
                id,
                &ResourceGrant {
                    member_subject: selected.user.clone(),
                    role: MemberRole::ReadWrite,
                    public_key: vec![1],
                    wrapped_key: vec![1],
                    state: GrantState::Ready,
                },
            )
            .expect("share Resource for caller listing");
        for is_shared in [true, false] {
            let response = app
                .clone()
                .oneshot(request(format!("/storage/{route}"), Some(route)))
                .await
                .expect("caller listing response");
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .expect("listing body");
            let items: Vec<Value> = serde_json::from_slice(&body).expect("caller listing JSON");
            assert_eq!(items.len(), own_count + usize::from(is_shared));
            let shared = items.iter().find(|item| item["id"] == id.to_string());
            assert_eq!(
                shared,
                is_shared
                    .then(|| serde_json::json!({
                        "id": id.to_string(), "name": name, "ownerSubject": other_user.to_string(),
                        "memberRole": "read-write"
                    }))
                    .as_ref()
            );
            if is_shared {
                grants
                    .remove(application_a, kind, id, &selected.user)
                    .expect("revoke grant");
            }
        }
    }

    let empty_user = Id::now_v7();
    let empty_application = Id::now_v7();
    let response = app
        .clone()
        .oneshot(request(
            format!(
                "/storage/catalog/resources?userId={empty_user}&applicationId={empty_application}"
            ),
            Some("management"),
        ))
        .await
        .expect("empty namespace inventory");
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body: Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("empty namespace response body"),
    )
    .expect("empty namespace response JSON");
    assert_eq!(body["items"], serde_json::json!([]));
    let namespace_id = Id::new_v5(&empty_application, empty_user.to_string().as_bytes());
    let registry = KvDatabase::open_shared(&embedded.storage, "storage-filesystem-namespaces")
        .expect("filesystem namespace registry")
        .client();
    assert!(
        registry
            .get(&format!("namespace:storage-filesystem:{namespace_id}"))
            .await
            .expect("read namespace registration")
            .is_none()
    );

    for (path, token, expected) in [
        (
            format!("/storage/catalog/resources?{pair}"),
            None,
            axum::http::StatusCode::UNAUTHORIZED,
        ),
        (
            format!("/storage/catalog/resources?{pair}"),
            Some("wrong-audience"),
            axum::http::StatusCode::UNAUTHORIZED,
        ),
        (
            format!("/storage/catalog/resources?{pair}"),
            Some("unassigned"),
            axum::http::StatusCode::FORBIDDEN,
        ),
        (
            "/storage/databases".into(),
            Some("management"),
            axum::http::StatusCode::UNAUTHORIZED,
        ),
    ] {
        let response = app
            .clone()
            .oneshot(request(path, token))
            .await
            .expect("denial response");
        assert_eq!(response.status(), expected);
    }

    let policy = ManagementService::new(
        DbPermissionRepo::new(client.clone()),
        DbRoleRepo::new(client.clone()),
    );
    let role = policy
        .list_user_roles_across_applications(administrator)
        .await
        .expect("administrator roles")
        .into_iter()
        .find(|role| role.application_id == management_application && role.name == "admin")
        .expect("Management admin role");
    let inventory_permission = policy
        .list_role_permissions(management_application, role.id)
        .await
        .expect("Management role permissions")
        .into_iter()
        .find(|permission| permission.name == "storage.catalog.read")
        .expect("inventory permission");
    policy
        .remove_permission_from_role(management_application, role.id, inventory_permission.id)
        .await
        .expect("revoke inventory permission");
    let response = app
        .clone()
        .oneshot(request(
            format!("/storage/catalog/resources?{pair}"),
            Some("management"),
        ))
        .await
        .expect("revoked inventory response");
    assert_eq!(response.status(), axum::http::StatusCode::FORBIDDEN);
    assert!(
        axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("revoked response body")
            .is_empty()
    );

    drop(app);
    drop(embedded);
    fs::remove_dir_all(root).expect("remove test database");
}

#[tokio::test]
async fn kv_catalog_routes_require_kv_audience_and_keep_sql_separate() {
    use axum::http::StatusCode;
    use of_model::contract::authorization_details::{
        AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
    };

    let root = env::temp_dir().join(format!("storage-kv-routes-{}", Id::now_v7()));
    let replicas = root.join("replicas");
    fs::create_dir_all(&replicas).expect("Replica root");
    let databases =
        Arc::new(DatabaseRuntime::new(&root.join("control"), &replicas).expect("Storage runtime"));
    let user = Id::now_v7();
    let application = Id::now_v7();
    let scope = Namespace {
        user: user.to_string(),
        application,
    };
    let (sql, _) = databases.create(&scope, None).expect("SQL Resource");
    let other_application = Id::now_v7();
    let idp = IdpClient::local(move |token| async move {
        let (audience, application, write) = match token.as_str() {
            "kv" => ("storage:kv", application, true),
            "kv-read" => ("storage:kv", application, false),
            "sql" => ("storage:databases", application, true),
            "other-app" => ("storage:kv", other_application, false),
            _ => return Err(storage_server::IdpIntrospectionError::InvalidToken),
        };
        let mut identity = management_identity(user, application, audience);
        identity.claims.resource = Some(audience.into());
        let mut actions = vec![StorageAuthorizationAction::Read];
        if write {
            actions.push(StorageAuthorizationAction::Write);
        }
        identity.claims.authorization_details = Some(vec![AuthorizationDetail::Storage(
            StorageAuthorizationDetail { actions },
        )]);
        Ok(identity)
    });
    let state = RouterState::new(
        "https://storage.example",
        iroh::SecretKey::generate().public().to_string(),
    )
    .with_idp_client(idp);
    let app = resource_router(state, Some(databases.clone()), None);
    let send = |method, path: String, token| {
        app.clone().oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"KV only"}"#))
                .expect("KV request"),
        )
    };
    let json = |response: axum::response::Response| async move {
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("KV body");
        serde_json::from_slice::<Value>(&body).expect("KV JSON")
    };
    let create = send("POST", "/storage/kv/create".into(), "kv")
        .await
        .expect("create response");
    assert_eq!(create.status(), StatusCode::CREATED);
    let created = json(create).await;
    let id = created["id"].as_str().expect("KV ID");
    let path = format!("/storage/kv/{id}");
    let detail = send("GET", path.clone(), "kv-read")
        .await
        .expect("detail response");
    assert_eq!(detail.status(), StatusCode::OK);
    assert_eq!(json(detail).await["applicationId"], application.to_string());
    let list = send("GET", "/storage/kv".into(), "kv-read")
        .await
        .expect("list response");
    assert_eq!(json(list).await, serde_json::json!([created]));
    for (method, path, token, expected) in [
        ("GET", path.clone(), "sql", StatusCode::UNAUTHORIZED),
        ("GET", path.clone(), "other-app", StatusCode::NOT_FOUND),
        (
            "GET",
            format!("/storage/kv/{}", sql.id),
            "kv",
            StatusCode::NOT_FOUND,
        ),
        (
            "GET",
            format!("/storage/databases/{id}"),
            "sql",
            StatusCode::NOT_FOUND,
        ),
        ("DELETE", path.clone(), "kv-read", StatusCode::FORBIDDEN),
        ("DELETE", path.clone(), "kv", StatusCode::NO_CONTENT),
        ("GET", path, "kv", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            send(method, path.clone(), token)
                .await
                .expect("KV response")
                .status(),
            expected,
            "{method} {path} as {token}"
        );
    }
    assert!(
        databases
            .get(&scope, sql.id)
            .expect("SQL catalog")
            .is_some()
    );
    drop(app);
    drop(databases);
    fs::remove_dir_all(root).expect("remove test state");
}
