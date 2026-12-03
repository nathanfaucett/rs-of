use std::sync::{Arc, Mutex};

use serde_json::json;

use super::StoreIdentity;
use crate::idp_client::IdpClient;

#[tokio::test]
async fn ws_requires_database_capability_and_rechecks_revocation() {
    let identity = StoreIdentity {
        store_id: uuid::Uuid::now_v7(),
        replica_id: uuid::Uuid::now_v7(),
        creation_epoch: 0,
        schema_fingerprint: [0; 32],
    };
    let response = Arc::new(Mutex::new(json!({
        "claims": { "type": "Bearer", "use": "Access", "exp": i64::MAX, "iat": 0, "nbf": 0,
            "iss": "https://idp.example", "aud": "storage:sync", "resource": "storage:sync",
            "authorization_details": [{ "type": "storage", "actions": ["read", "write"] }],
            "client_id": "client", "sub": "alice", "principal_type": "user", "scope": "" },
        "applicationId": uuid::Uuid::now_v7().to_string()
    })));
    let current = response.clone();
    let idp = IdpClient::local(move |_| {
        let current = current.clone();
        async move {
            Ok(
                serde_json::from_value(current.lock().expect("claims lock").clone())
                    .expect("introspection"),
            )
        }
    });
    let baseline = response.lock().expect("claims lock").clone();
    let expected = super::authorize_session(
        &idp,
        "resource-token",
        &identity,
        super::AttachDirection::Bidirectional,
        true,
    )
    .await
    .expect("scoped capability");
    let authorization = super::SessionAuthorization {
        idp: &idp,
        token: "resource-token",
        identity: &identity,
        expected: &expected,
    };
    for (pointer, value) in [
        ("/claims/aud", json!("https://idp.example/userinfo")),
        ("/claims/resource", json!("storage:filesystems")),
        ("/claims/principal_type", json!("client")),
        ("/claims/exp", json!(0)),
        ("/claims/nbf", json!(i64::MAX)),
        ("/claims/authorization_details/0/actions", json!(["read"])),
        ("/claims/authorization_details/0/actions", json!(["write"])),
    ] {
        let mut changed = baseline.clone();
        *changed.pointer_mut(pointer).expect("fixture field") = value;
        *response.lock().expect("claims lock") = changed;
        assert!(
            authorization.check().await.is_err(),
            "must reject {pointer}"
        );
    }
    for (pointer, value) in [
        ("/claims/sub", json!("bob")),
        ("/applicationId", json!(uuid::Uuid::now_v7().to_string())),
    ] {
        let mut changed = baseline.clone();
        *changed.pointer_mut(pointer).expect("fixture field") = value;
        *response.lock().expect("claims lock") = changed;
        assert!(
            authorization.check().await.is_err(),
            "session scope cannot change at {pointer}"
        );
    }
    *response.lock().expect("claims lock") = baseline;
    authorization
        .check()
        .await
        .expect("same capability can retry");
}
