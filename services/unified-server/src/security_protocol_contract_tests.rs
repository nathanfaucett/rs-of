use std::{io::ErrorKind, sync::Arc};

use device_service::{DeviceSecurity, ofdb::schema::up as declare_device_schema};
use idp_service::{IdpHistory, ofdb::up as declare_idp_schema};
use iroh::{SecretKey, endpoint::presets::Minimal};
use iroh_chain::{EndpointIdStore, Server};
use management_service::{ManagementHistory, ofdb::up as declare_management_schema};
use ofdb_sql::{Database, SqlTranslator};
use tokio_util::sync::CancellationToken;

use crate::installation_security::{SecurityContext, SecurityProtocol};

#[tokio::test]
async fn owner_rejects_unreviewed_public_schema() {
    let idp = Arc::new(Database::in_memory());
    declare_idp_schema(&idp.client())
        .await
        .expect("identity schema");
    declare_management_schema(&idp.client())
        .await
        .expect("Management schema");
    let devices = Arc::new(Database::in_memory());
    declare_device_schema(&devices)
        .await
        .expect("Device schema");
    let server =
        Server::bind_with_secret_key(Minimal, SecretKey::generate(), EndpointIdStore::default())
            .await
            .expect("local endpoint");
    let protocol = SecurityProtocol::new(
        server.clone(),
        IdpHistory::new(Arc::clone(&idp)),
        ManagementHistory::new(idp),
        DeviceSecurity::new(Arc::clone(&devices)),
        "https://installation.example".into(),
        CancellationToken::new(),
    );
    protocol
        .validate_local_schema(SecurityContext::Device)
        .await
        .expect("reviewed owner schemas");
    devices
        .client()
        .translate_and_execute(
            "ALTER TABLE devices ADD COLUMN unreviewed TEXT",
            &SqlTranslator,
        )
        .await
        .expect("unreviewed column");
    let error = protocol
        .validate_local_schema(SecurityContext::Device)
        .await
        .expect_err("unknown fields must not synchronize");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    server.endpoint().close().await;
}

#[tokio::test]
async fn idp_schema_review_does_not_depend_on_other_histories() {
    let idp = Arc::new(Database::in_memory());
    declare_idp_schema(&idp.client())
        .await
        .expect("identity schema");
    let devices = Arc::new(Database::in_memory());
    let server =
        Server::bind_with_secret_key(Minimal, SecretKey::generate(), EndpointIdStore::default())
            .await
            .expect("local endpoint");
    let protocol = SecurityProtocol::new(
        server.clone(),
        IdpHistory::new(Arc::clone(&idp)),
        ManagementHistory::new(Arc::clone(&devices)),
        DeviceSecurity::new(Arc::clone(&devices)),
        "https://installation.example".into(),
        CancellationToken::new(),
    );
    protocol
        .validate_local_schema(SecurityContext::Idp)
        .await
        .expect("reviewed owner schemas");
    idp.client()
        .translate_and_execute(
            "ALTER TABLE users ADD COLUMN unreviewed TEXT",
            &SqlTranslator,
        )
        .await
        .expect("unreviewed column");
    let error = protocol
        .validate_local_schema(SecurityContext::Idp)
        .await
        .expect_err("unknown fields must not synchronize");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    server.endpoint().close().await;
}

#[tokio::test]
async fn device_context_reviews_combined_management_and_device_histories() {
    let idp = Arc::new(Database::in_memory());
    declare_idp_schema(&idp.client())
        .await
        .expect("identity schema");
    declare_management_schema(&idp.client())
        .await
        .expect("Management schema");
    let devices = Arc::new(Database::in_memory());
    declare_device_schema(&devices)
        .await
        .expect("Device schema");
    let server =
        Server::bind_with_secret_key(Minimal, SecretKey::generate(), EndpointIdStore::default())
            .await
            .expect("local endpoint");
    let protocol = SecurityProtocol::new(
        server.clone(),
        IdpHistory::new(Arc::clone(&idp)),
        ManagementHistory::new(Arc::clone(&idp)),
        DeviceSecurity::new(Arc::clone(&devices)),
        "https://installation.example".into(),
        CancellationToken::new(),
    );
    protocol
        .validate_local_schema(SecurityContext::Device)
        .await
        .expect("reviewed Management and Device histories");
    idp.client()
        .translate_and_execute(
            "ALTER TABLE roles ADD COLUMN unreviewed TEXT",
            &SqlTranslator,
        )
        .await
        .expect("unreviewed Management column");
    let error = protocol
        .validate_local_schema(SecurityContext::Device)
        .await
        .expect_err("unreviewed Management column rejects the combined Device context");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    protocol
        .validate_local_schema(SecurityContext::Idp)
        .await
        .expect("IdP review stays independent of the other owner histories");
    server.endpoint().close().await;
}
