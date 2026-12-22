use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::SecretKey;
use of_model::{
    device::contract::{
        device_pairing::DevicePairingApprovalPayload,
        device_self_revocation::device_self_revocation_payload,
    },
    idp::contract::{
        permission_evaluation::{INSTALLATION_POLICY_ID, IdentityAction},
        service_scopes::MANAGEMENT_DEVICE_LOOKUP_SCOPE,
    },
};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

use super::{OwnerFixture, assert_status, exchange_token, frontend_token, grant, response_json};

#[tokio::test]
async fn signed_pairing_and_self_revocation_update_endpoint_lookup() {
    let fixture = OwnerFixture::start().await;
    let OwnerFixture {
        client,
        base,
        management,
        ..
    } = &fixture;
    let idp = format!("{base}/idp");
    let device = format!("{base}/device");
    let storage = format!("{base}/storage");
    let admin = fixture.sign_in("admin@local.test", "password").await;
    let actor = fixture.subject(&admin).await;
    let idp_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin,
        &idp,
        None,
    )
    .await;
    let frontend = frontend_token(
        client,
        base,
        &admin,
        "01a22309-c40d-7063-af4b-122c916579d2",
        "http://localhost:5173/callback",
    )
    .await;
    let frontend = text(&frontend, "access_token");
    let actor_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7063-af4b-122c916579d2",
        frontend,
        &device,
        None,
    )
    .await;
    grant(
        management,
        INSTALLATION_POLICY_ID,
        actor,
        "device-lifecycle-fixture",
        &[
            IdentityAction::DevicesEnroll.permission(),
            IdentityAction::DeviceRestrictionsUpdate.permission(),
        ],
    )
    .await;

    let first_key = SecretKey::generate().public().to_string();
    enroll(client, &device, &actor_token, &first_key).await;
    let second_secret = SecretKey::generate();
    let second_key = second_secret.public().to_string();
    let (pending, proof) = pairing(client, &device, &actor_token, &first_key, &second_secret).await;
    let second_id = text(&pending, "id");
    let approval = format!("{device}/devices/pairings/{second_id}/approve");
    let approve = |token: &str| client.post(&approval).bearer_auth(token).json(&proof);
    let pending_list = || {
        client
            .get(format!("{device}/devices/enrollments"))
            .bearer_auth(&actor_token)
    };
    let before = response_json(pending_list()).await;
    assert!(
        before
            .as_array()
            .expect("pending Device list")
            .contains(&pending)
    );

    let other = fixture.sign_in("other-user", "other-password").await;
    let other_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &other,
        &device,
        None,
    )
    .await;
    assert_status(approve(&other_token), StatusCode::FORBIDDEN).await;
    assert_eq!(response_json(pending_list()).await, before);
    let approved = response_json(approve(&actor_token)).await;
    assert_eq!(approved["id"], second_id);
    assert_eq!(approved["publicKey"], second_key);
    assert_eq!(approved["state"], "approved");
    let storage_token = storage_endpoint_lookup_token(client, &idp, &storage, &idp_token).await;

    assert_signed_self_revocation(client, &device, &actor_token, &first_key, &storage_token).await;
}

async fn assert_signed_self_revocation(
    client: &Client,
    device: &str,
    actor_token: &str,
    first_key: &str,
    storage_token: &str,
) {
    let self_secret = SecretKey::generate();
    let public_key = self_secret.public().to_string();
    let (pending, proof) = pairing(client, device, actor_token, first_key, &self_secret).await;
    let self_id = text(&pending, "id");
    let approved = response_json(
        client
            .post(format!("{device}/devices/pairings/{self_id}/approve"))
            .bearer_auth(actor_token)
            .json(&proof),
    )
    .await;
    assert_eq!(approved["state"], "approved");
    let revoke_self = |payload: &str| {
        client
            .post(format!("{device}/devices/revoke-self"))
            .json(&json!({
                "publicKey": public_key, "signature": signature(&self_secret, payload),
            }))
    };
    let devices = || {
        client
            .get(format!("{device}/devices"))
            .bearer_auth(actor_token)
    };
    let before = response_json(devices()).await;
    assert_status(revoke_self("wrong purpose"), StatusCode::FORBIDDEN).await;
    assert_eq!(response_json(devices()).await, before);
    let lookup = || {
        client
            .get(format!("{device}/devices/endpoints/{public_key}"))
            .bearer_auth(storage_token)
    };
    assert_eq!(response_json(lookup()).await["deviceId"], self_id);
    assert_status(
        revoke_self(&device_self_revocation_payload(&public_key)),
        StatusCode::OK,
    )
    .await;
    assert_status(lookup(), StatusCode::NOT_FOUND).await;
}

#[tokio::test]
async fn approved_device_key_reads_only_its_exact_storage_replication_policy() {
    let fixture = OwnerFixture::start().await;
    let OwnerFixture { client, base, .. } = &fixture;
    let device = format!("{base}/device");
    let storage = format!("{base}/storage");
    let admin = fixture.sign_in("admin@local.test", "password").await;
    let user_id = fixture.subject(&admin).await.to_string();
    let device_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin,
        &device,
        None,
    )
    .await;

    let accepting_secret = SecretKey::generate();
    let accepting_key = accepting_secret.public().to_string();
    let accepting = enroll(client, &device, &device_token, &accepting_key).await;
    let accepting_id = text(&accepting, "id");
    let joined_secret = SecretKey::generate();
    let joined_key = joined_secret.public().to_string();
    let (pending, proof) = pairing(
        client,
        &device,
        &device_token,
        &accepting_key,
        &joined_secret,
    )
    .await;
    let joined_id = text(&pending, "id").to_owned();
    let approved = response_json(
        client
            .post(format!("{device}/devices/pairings/{joined_id}/approve"))
            .bearer_auth(&device_token)
            .json(&proof),
    )
    .await;
    assert_eq!(approved["state"], "approved");

    let app_client = "01a22309-c40d-7063-af4b-122c916579d2";
    let app_token = frontend_token(
        client,
        base,
        &admin,
        app_client,
        "http://localhost:5173/callback",
    )
    .await;
    let user_token = text(&app_token, "access_token");
    let write = super::exchange_storage(
        client,
        base,
        app_client,
        user_token,
        "storage:databases",
        "write",
    )
    .await;
    let read = super::exchange_storage(
        client,
        base,
        app_client,
        user_token,
        "storage:databases",
        "read",
    )
    .await;
    let shared = response_json(
        client
            .post(format!("{storage}/databases"))
            .bearer_auth(&write)
            .json(&json!({"name":"Selected SQL"})),
    )
    .await;
    let shared_id = text(&shared, "id").to_owned();
    let shared_detail = response_json(
        client
            .get(format!("{storage}/databases/{shared_id}"))
            .bearer_auth(&read),
    )
    .await;
    let application_id = text(&shared_detail, "applicationId");
    let unselected = response_json(
        client
            .post(format!("{storage}/databases"))
            .bearer_auth(&write)
            .json(&json!({"name":"Not selected SQL"})),
    )
    .await;
    let unselected_id = text(&unselected, "id").to_owned();
    let management_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin,
        "idp-management",
        None,
    )
    .await;
    for (device_id, resource_id) in [
        (accepting_id, shared_id.as_str()),
        (joined_id.as_str(), shared_id.as_str()),
        (accepting_id, unselected_id.as_str()),
    ] {
        let response = client
            .put(format!("{storage}/selections"))
            .bearer_auth(&management_token)
            .json(&json!({
                "deviceId":device_id,
                "userId":user_id,
                "applicationId":application_id,
                "resourceKind":"sql",
                "resourceId":resource_id,
            }))
            .send()
            .await
            .expect("public Storage Selection");
        let status = response.status();
        let body = response.text().await.expect("Storage Selection response");
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    let challenge =
        response_json(client.post(format!("{storage}/native/replication/policy/challenge"))).await;
    let challenge = text(&challenge, "challenge");
    let payload = format!("storage-native-policy-v1\n{joined_key}\n{challenge}");
    let request = json!({
        "endpointId":joined_key,
        "challenge":challenge,
        "signature":signature(&joined_secret, &payload),
    });
    let response = response_json(
        client
            .post(format!("{storage}/native/replication/policy"))
            .json(&request),
    )
    .await;
    assert_eq!(response["device"]["deviceId"], joined_id);
    assert_eq!(response["device"]["endpointId"], joined_key);
    let devices = response["devices"]
        .as_array()
        .expect("approved Device inventory");
    assert!(devices.iter().any(|item| item["deviceId"] == joined_id));
    assert!(devices.iter().any(|item| item["deviceId"] == accepting_id));
    let resources = response["resources"]
        .as_array()
        .expect("selected Resources");
    assert!(resources.iter().any(|item| {
        item["userId"] == user_id
            && item["applicationId"] == application_id
            && item["resourceKind"] == "sql"
            && item["resourceId"] == shared_id
            && item["deleted"] == false
    }));
    assert!(
        !resources
            .iter()
            .any(|item| item["resourceId"] == unselected_id)
    );
    let selections = response["selections"].as_array().expect("exact Selections");
    assert_eq!(
        selections
            .iter()
            .filter(|item| item["resourceId"] == shared_id)
            .count(),
        2
    );
    assert!(
        !selections
            .iter()
            .any(|item| item["resourceId"] == unselected_id)
    );

    let replay = client
        .post(format!("{storage}/native/replication/policy"))
        .json(&request)
        .send()
        .await
        .expect("policy proof replay response");
    assert_eq!(replay.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn blocked_user_with_an_existing_device_token_and_enroll_grant_cannot_approve() {
    let fixture = OwnerFixture::start().await;
    let OwnerFixture {
        client,
        base,
        management,
        ..
    } = &fixture;
    let idp = format!("{base}/idp");
    let device = format!("{base}/device");
    let admin = fixture.sign_in("admin@local.test", "password").await;
    let actor = fixture.subject(&admin).await;
    let idp_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin,
        &idp,
        None,
    )
    .await;
    let actor_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin,
        &device,
        None,
    )
    .await;
    grant(
        management,
        INSTALLATION_POLICY_ID,
        actor,
        "block-fixture",
        &[IdentityAction::UsersBlock.permission()],
    )
    .await;
    let first_key = SecretKey::generate().public().to_string();
    enroll(client, &device, &actor_token, &first_key).await;
    let (pending, proof) = pairing(
        client,
        &device,
        &actor_token,
        &first_key,
        &SecretKey::generate(),
    )
    .await;
    let other = fixture.sign_in("other-user", "other-password").await;
    let other_id = fixture.subject(&other).await;
    let other_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &other,
        &device,
        None,
    )
    .await;
    grant(
        management,
        INSTALLATION_POLICY_ID,
        other_id,
        "pairing-fixture",
        &[IdentityAction::DevicesEnroll.permission()],
    )
    .await;
    assert_status(
        client
            .post(format!("{idp}/users/{other_id}/block"))
            .bearer_auth(idp_token)
            .json(&json!({"blocked": true})),
        StatusCode::OK,
    )
    .await;

    let id = text(&pending, "id");
    let response = client
        .post(format!("{device}/devices/pairings/{id}/approve"))
        .bearer_auth(other_token)
        .json(&proof)
        .send()
        .await
        .expect("blocked actor response");
    let status = response.status();
    let after = response_json(
        client
            .get(format!("{device}/devices/enrollments"))
            .bearer_auth(actor_token),
    )
    .await;
    assert!(
        matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
            && after
                .as_array()
                .expect("pending Device list")
                .contains(&pending),
        "blocked actor must not approve Device {id}; HTTP {status}, pending list: {after}"
    );
}

async fn enroll(client: &Client, device: &str, token: &str, public_key: &str) -> Value {
    let first = response_json(
        client
            .post(format!("{device}/devices/enrollments"))
            .bearer_auth(token)
            .json(&json!({
                "name": "Accepting Device", "publicKey": public_key, "address": "127.0.0.1:23456",
            })),
    )
    .await;
    assert_eq!(first["state"], "approved");
    first
}

async fn pairing(
    client: &Client,
    device: &str,
    token: &str,
    accepting_key: &str,
    secret: &SecretKey,
) -> (Value, Value) {
    let pairings = format!("{device}/devices/pairings");
    let pending = response_json(client.post(&pairings).bearer_auth(token).json(&json!({
        "name": "Paired Device", "publicKey": secret.public().to_string(),
        "acceptingPublicKey": accepting_key, "address": "127.0.0.1:23457",
    })))
    .await;
    assert_eq!(pending["state"], "pending");
    let id = text(&pending, "id");
    let payload: DevicePairingApprovalPayload = serde_json::from_value(
        response_json(
            client
                .get(format!("{pairings}/{id}/payload"))
                .bearer_auth(token),
        )
        .await,
    )
    .expect("string pairing payload");
    (
        pending,
        json!({"signature": signature(secret, &payload.payload)}),
    )
}

async fn storage_endpoint_lookup_token(
    client: &Client,
    idp: &str,
    storage: &str,
    admin: &str,
) -> String {
    let scopes = [MANAGEMENT_DEVICE_LOOKUP_SCOPE];
    let registration = response_json(client.post(format!("{idp}/oauth2/register")).bearer_auth(admin).json(&json!({
        "application": {"uri": idp}, "client_name": "Test Storage service",
        "client_type": "confidential", "profile": "web_application", "allowed_grant_types": ["client_credentials"],
        "allowed_audiences": [storage], "allowed_scopes": scopes, "token_endpoint_auth_method": "client_secret_post",
    }))).await;
    let token = response_json(client.post(format!("{idp}/oauth2/token")).form(&[
        ("grant_type", "client_credentials"),
        ("audience", storage),
        ("scope", &scopes.join(" ")),
        ("client_id", text(&registration, "client_id")),
        ("client_secret", text(&registration, "client_secret")),
    ]))
    .await;
    text(&token, "access_token").to_owned()
}

fn signature(secret: &SecretKey, payload: &str) -> String {
    URL_SAFE_NO_PAD.encode(secret.sign(payload.as_bytes()).to_bytes())
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().expect("required string field")
}
