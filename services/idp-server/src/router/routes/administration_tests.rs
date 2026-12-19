use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    response::Response,
};
use of_model::id::Id;
use of_model::idp::contract::permission_evaluation::MANAGEMENT_UI_APPLICATION_URI;
use of_model::idp::contract::{
    application_registration::ApplicationRegistration, client_profile::ClientProfile,
    client_registration::ClientRegistration, client_type::ClientType, grant_type::GrantType,
    token_endpoint_auth_method::TokenEndpointAuthMethod,
};

use tower::ServiceExt;

use crate::owner_test_fixture::{OwnerFixture, owner_fixture, user_token};

const LOGIN_CLIENT: &str = "01a22309-c40d-7249-b58f-a3d2c2ee94af";

fn run<F, T>(test: F)
where
    F: FnOnce() -> T + Send + 'static,
    T: Future<Output = ()>,
{
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Client list test runtime")
                .block_on(test());
        })
        .expect("Client list test thread")
        .join()
        .expect("Client list test task");
}

async fn setup() -> (OwnerFixture, Router, String, Id) {
    let fixture = owner_fixture().await;
    let login_application = fixture
        .state
        .oauth2_service
        .application_id_for_client(LOGIN_CLIENT)
        .await
        .expect("login Application");
    let token = user_token(&fixture, "idp-services").await;
    let router = crate::router::openapi_router::openapi_router(fixture.state.clone(), "").into();
    (fixture, router, token, login_application)
}

async fn call(
    router: &Router,
    token: &str,
    application_id: Id,
    offset: u32,
    limit: u32,
) -> Response {
    router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/applications/{application_id}/clients?offset={offset}&limit={limit}"
                ))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .expect("Application Client list request"),
        )
        .await
        .expect("Application Client list response")
}

async fn client_page(response: Response) -> Vec<ClientRegistration> {
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("Client list body");
    let value: serde_json::Value = serde_json::from_slice(&body).expect("Client list JSON");
    assert!(
        value
            .as_array()
            .expect("Client list array")
            .iter()
            .all(|client| client.get("client_secret").is_none()
                && client.get("client_secret_hash").is_none())
    );
    serde_json::from_value(value).expect("Client registrations")
}

struct TestClient {
    client_id: String,
    application_id: Id,
}

async fn register_infrastructure(
    fixture: &OwnerFixture,
    application_uri: &str,
    client_name: &str,
) -> TestClient {
    let (registration, application_id) = fixture
        .state
        .oauth2_service
        .provision_local_client(
            ClientRegistration {
                application: ApplicationRegistration {
                    name: Some(client_name.into()),
                    uri: application_uri.into(),
                    description: None,
                },
                client_id: Some(Id::now_v7().to_string()),
                client_secret: Some("infrastructure-secret".into()),
                client_id_issued_at: None,
                client_secret_expires_at: None,
                client_name: client_name.into(),
                client_uri: None,
                logo_uri: None,
                contacts: vec![],
                terms_of_service_uri: None,
                policy_uri: None,
                client_type: ClientType::Confidential,
                profile: ClientProfile::Web,
                redirect_uris: vec![],
                allowed_grant_types: vec![GrantType::ClientCredentials],
                response_types: vec![],
                allowed_scopes: vec!["idp.token.validate".into()],
                allowed_audiences: vec!["idp-services".into()],
                token_endpoint_auth_method: TokenEndpointAuthMethod::ClientSecretBasic,
                software_statement: None,
                software_id: None,
                software_version: None,
            },
            |_, _| Ok(()),
        )
        .await
        .expect("infrastructure Client");
    TestClient {
        client_id: registration.client_id.expect("Client ID"),
        application_id,
    }
}

async fn register_application_client(fixture: &OwnerFixture, application_uri: &str) -> TestClient {
    let mut registration = fixture
        .state
        .oauth2_service
        .get_client(LOGIN_CLIENT)
        .await
        .expect("login Client template");
    registration.application = ApplicationRegistration {
        name: Some("Application Client".into()),
        uri: application_uri.into(),
        description: None,
    };
    registration.client_id = Some(Id::now_v7().to_string());
    registration.client_secret = Some("application-secret".into());
    let (registration, application_id) = fixture
        .state
        .oauth2_service
        .provision_local_client(registration, |_, _| Ok(()))
        .await
        .expect("Application Client");
    TestClient {
        client_id: registration.client_id.expect("Client ID"),
        application_id,
    }
}

async fn cleanup(fixture: OwnerFixture, router: Router) {
    drop(router);
    fixture.server.endpoint().close().await;
    let root = fixture.root.clone();
    drop(fixture);
    std::fs::remove_dir_all(root).expect("remove Client list fixture");
}

#[test]
fn initial_operator_lists_login_infrastructure_mixed_and_empty_client_pages() {
    run(|| async {
        let (fixture, router, token, management_application) = setup().await;
        let mut management = fixture
            .state
            .oauth2_service
            .get_application(management_application)
            .await
            .expect("Management Application");
        management.uri = MANAGEMENT_UI_APPLICATION_URI.into();
        fixture
            .state
            .oauth2_service
            .update_application(management)
            .await
            .expect("set Management Application URI");
        let empty_application = fixture
            .state
            .oauth2_service
            .create_application(
                "Empty Application".into(),
                "https://empty-application.test".into(),
                None,
            )
            .await
            .expect("empty Application");

        assert_eq!(
            call(&router, &token, management_application, 0, 100)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(&router, &token, empty_application.id, 0, 100)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );

        management_service::ofdb::provision_initial_operator(
            &fixture.management.client(),
            fixture.owner,
            management_application,
        )
        .await
        .expect("initial operator policy");

        let login = client_page(call(&router, &token, management_application, 0, 100).await).await;
        assert_eq!(login.len(), 1);
        assert_eq!(login[0].client_id.as_deref(), Some(LOGIN_CLIENT));
        assert_eq!(login[0].application.uri, MANAGEMENT_UI_APPLICATION_URI);
        assert_eq!(
            client_page(call(&router, &token, empty_application.id, 0, 100).await).await,
            [] as [of_model::idp::contract::ClientRegistration; 0]
        );

        for (uri, name) in [
            (
                management_service::service::MANAGEMENT_APPLICATION_URI,
                "Management infrastructure",
            ),
            ("https://storage.test", "Storage infrastructure"),
        ] {
            let client = register_infrastructure(&fixture, uri, name).await;
            let page =
                client_page(call(&router, &token, client.application_id, 0, 100).await).await;
            assert_eq!(page.len(), 1);
            assert_eq!(
                page[0].client_id.as_deref(),
                Some(client.client_id.as_str())
            );
        }

        register_application_client(
            &fixture,
            management_service::service::MANAGEMENT_APPLICATION_URI,
        )
        .await;
        let mixed_application = fixture
            .state
            .oauth2_service
            .application_id_for_uri(management_service::service::MANAGEMENT_APPLICATION_URI)
            .await
            .expect("management Application");
        assert_eq!(
            client_page(call(&router, &token, mixed_application, 0, 100).await)
                .await
                .len(),
            2
        );

        let mixed = register_infrastructure(
            &fixture,
            MANAGEMENT_UI_APPLICATION_URI,
            "Mixed infrastructure",
        )
        .await;
        let page = client_page(call(&router, &token, management_application, 0, 100).await).await;
        assert_eq!(page.len(), 2);
        assert!(
            page.iter()
                .any(|client| client.client_id.as_deref() == Some(mixed.client_id.as_str()))
        );
        assert_eq!(
            client_page(call(&router, &token, management_application, 1, 1).await)
                .await
                .len(),
            1
        );
        assert_eq!(
            client_page(call(&router, &token, management_application, 2, 1).await).await,
            [] as [of_model::idp::contract::ClientRegistration; 0]
        );
        cleanup(fixture, router).await;
    });
}

#[test]
fn application_only_policy_cannot_omit_infrastructure_clients_from_a_mixed_page() {
    run(|| async {
        let (fixture, router, token, login_application) = setup().await;
        let infrastructure =
            register_infrastructure(&fixture, "https://approval.test", "Mixed infrastructure")
                .await;
        management_service::ofdb::provision_seeded_application_admin(
            &fixture.management.client(),
            login_application,
            fixture.owner,
        )
        .await
        .expect("Application-only Client policy");

        assert_eq!(
            call(&router, &token, login_application, 0, 100)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        fixture
            .state
            .oauth2_service
            .delete_client(&infrastructure.client_id)
            .await
            .expect("remove infrastructure Client");
        assert_eq!(
            client_page(call(&router, &token, login_application, 0, 100).await)
                .await
                .len(),
            1
        );
        assert_eq!(
            client_page(call(&router, &token, login_application, 100, 1).await).await,
            [] as [of_model::idp::contract::ClientRegistration; 0]
        );

        let empty_application = fixture
            .state
            .oauth2_service
            .create_application(
                "Other empty Application".into(),
                "https://other-empty-application.test".into(),
                None,
            )
            .await
            .expect("other empty Application");
        assert_eq!(
            call(&router, &token, empty_application.id, 0, 100)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        let infrastructure = register_infrastructure(
            &fixture,
            management_service::service::MANAGEMENT_APPLICATION_URI,
            "Management infrastructure",
        )
        .await;
        assert_eq!(
            call(&router, &token, infrastructure.application_id, 0, 100)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        cleanup(fixture, router).await;
    });
}
