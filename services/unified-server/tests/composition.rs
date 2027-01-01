#![cfg(all(feature = "cli", feature = "test-fixtures"))]

use std::{
    fs,
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo},
};
use of_model::{
    id::Id,
    idp::contract::permission_evaluation::{INSTALLATION_POLICY_ID, IdentityAction},
};
use reqwest::{Client, Method, RequestBuilder, StatusCode, redirect::Policy};
use serde_json::{Value, json};
use tokio::{net::TcpListener as AsyncTcpListener, task::JoinHandle, time::sleep};
use tokio_tungstenite::{connect_async, tungstenite::Message};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn fresh_server_authenticates_all_clients_and_restarts() {
    smoke().await;
}

#[tokio::test]
async fn portless_server_restarts_with_retained_state() {
    let root = tempfile::tempdir().expect("fresh performance directory");
    let listener = TcpListener::bind("127.0.0.1:0").expect("available port");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(100))
        .build()
        .expect("HTTP client");
    for restart in 0..2 {
        let started = Instant::now();
        let mut server = Server(
            Command::new(env!("CARGO_BIN_EXE_unified-server"))
                .args(["seeded", "--data-dir"])
                .arg(root.path())
                .env("PORT", port.to_string())
                .env("PORTLESS_URL", format!("http://127.0.0.1:{port}"))
                .stdout(Stdio::null())
                .spawn()
                .expect("start local server"),
        );
        loop {
            assert!(
                server.0.try_wait().expect("child status").is_none(),
                "server exited"
            );
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "startup exceeded three seconds"
            );
            if client
                .get(format!("http://127.0.0.1:{port}/idp/health"))
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
            {
                assert!(
                    started.elapsed() < Duration::from_secs(3),
                    "startup exceeded three seconds"
                );
                eprintln!("server restart {restart} ready in {:?}", started.elapsed());
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
        tokio::time::timeout(Duration::from_secs(3), async {
            let (mut signaling, _) =
                connect_async(format!("ws://127.0.0.1:{port}/signaling/v1/ws"))
                    .await
                    .expect("upgrade mounted signaling socket");
            let join = json!({"type": "join", "room": "ab".repeat(32), "metadata": {}});
            signaling
                .send(Message::Text(join.to_string().into()))
                .await
                .expect("send Room join");
            let event = signaling
                .next()
                .await
                .expect("Room reply")
                .expect("read Room reply");
            let event: Value = serde_json::from_str(event.to_text().expect("text Room reply"))
                .expect("JSON Room reply");
            assert_eq!(event["type"], "joined");
            assert_eq!(event["peers"], json!([]));
        })
        .await
        .expect("signaling join deadline");
        for origin in [
            "https://management.localhost:1355",
            "https://password-manager.localhost:1355",
            "https://logger.localhost:1355",
        ] {
            let response = client
                .request(
                    Method::OPTIONS,
                    format!("http://127.0.0.1:{port}/idp/oauth2/token"),
                )
                .header("origin", origin)
                .header("access-control-request-method", "POST")
                .send()
                .await
                .expect("default frontend CORS preflight");
            assert_eq!(response.headers()["access-control-allow-origin"], origin);
        }
    }
}

async fn smoke() {
    let root = tempfile::tempdir().expect("temporary data directory");
    let seed = tempfile::NamedTempFile::new().expect("optional seed file");
    fs::write(
        seed.path(),
        br#"{"users":[{"username":"test-user","password":"test-password"}]}"#,
    )
    .expect("seed JSON");
    let listener = TcpListener::bind("127.0.0.1:0").expect("available port");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    let base = format!("http://127.0.0.1:{port}");
    let mut retained_jwks = None;
    let mut retained_resource = None;
    let mut retained_filesystem = None;
    let mut startup_times = Vec::new();
    for restart in 0..2 {
        let (server, client, elapsed) =
            start_seeded(root.path(), port, &base, Some(seed.path())).await;
        startup_times.push(elapsed);
        assert_local_surface(&client, &base, root.path(), &mut retained_jwks).await;
        authenticate(&client, &base, restart == 0).await;
        exercise_retained_resources(
            &client,
            &base,
            root.path(),
            &mut retained_filesystem,
            &mut retained_resource,
        )
        .await;
        drop(server);
    }
    eprintln!(
        "four-owner health, sign-in, PKCE and restart passed; startup times: {startup_times:?}"
    );
    assert!(root.path().join("unified.redb").is_file());
    assert!(!root.path().join("tls").exists());
    for owner in ["idp", "device", "management", "storage"] {
        assert!(
            !root
                .path()
                .join(owner)
                .join(format!("{owner}.redb"))
                .exists()
        );
        assert!(!root.path().join(format!("{owner}.setup-host")).exists());
    }
}

async fn assert_local_surface(
    client: &reqwest::Client,
    base: &str,
    root: &Path,
    retained_jwks: &mut Option<Value>,
) {
    let mut entries = fs::read_dir(root)
        .expect("local data directory")
        .map(|entry| entry.expect("directory entry").file_name())
        .collect::<Vec<_>>();
    entries.sort();
    assert_eq!(
        entries,
        vec!["idp-signing.secret", "replicas", "unified.redb"],
        "local restart must retain separate control and Replica stores"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(root.join("unified.redb"))
                .expect("database metadata")
                .permissions()
                .mode()
                & 0o077,
            0
        );
    };
    for owner in ["idp", "device", "management", "storage"] {
        assert_eq!(
            client
                .get(format!("{base}/{owner}/health"))
                .send()
                .await
                .expect("health")
                .status(),
            200,
            "{owner}"
        );
        for path in [
            format!("/{owner}/{owner}/health"),
            format!("/{owner}/setup/owner/status"),
        ] {
            assert_eq!(
                client
                    .get(format!("{base}{path}"))
                    .send()
                    .await
                    .expect("absent route")
                    .status(),
                404,
                "{path}"
            );
        }
    }
    let discovery = client
        .get(format!("{base}/idp/.well-known/openid-configuration"))
        .header("origin", "http://localhost:5173")
        .send()
        .await
        .expect("discovery");
    assert_eq!(discovery.headers()["x-of-seeded-fixture"], "1");
    assert_eq!(
        discovery.headers()["access-control-expose-headers"],
        "x-of-seeded-fixture"
    );
    let metadata: Value = discovery.json().await.expect("metadata");
    assert_eq!(metadata["issuer"], format!("{base}/idp"));
    assert_eq!(
        metadata["token_endpoint"],
        format!("{base}/idp/oauth2/token")
    );
    assert_eq!(
        metadata["authorization_endpoint"],
        format!("{base}/idp/oauth2/auth")
    );
    for origin in ["http://localhost:5173", "http://localhost:5174"] {
        let response = client
            .request(Method::OPTIONS, format!("{base}/idp/oauth2/token"))
            .header("origin", origin)
            .header("access-control-request-method", "POST")
            .send()
            .await
            .expect("CORS preflight");
        assert_eq!(response.headers()["access-control-allow-origin"], origin);
    }
    let response = client
        .get(format!("{base}/idp/.well-known/jwks.json"))
        .send()
        .await
        .expect("local JWKS over HTTP");
    assert_eq!(response.status(), 200);
    let jwks: Value = response.json().await.expect("JWKS JSON");
    let keys = jwks["keys"].as_array().expect("JWKS keys");
    let _first_key = keys.first().expect("JWKS key");
    if let Some(previous) = &retained_jwks {
        assert_eq!(&jwks, previous, "restart must retain the signing key");
    }
    *retained_jwks = Some(jwks);
}

async fn exercise_retained_resources(
    client: &reqwest::Client,
    base: &str,
    root: &Path,
    retained_filesystem: &mut Option<String>,
    retained_resource: &mut Option<String>,
) {
    let token = client
        .post(format!("{base}/idp/oauth2/token"))
        .form(&[
            ("grant_type", "password"),
            ("client_id", "01a22309-c40d-7a69-be00-aafa0eda997c"),
            ("username", "test-user"),
            ("password", "test-password"),
            ("scope", "openid"),
        ])
        .send()
        .await
        .expect("seed user sign-in");
    assert_eq!(token.status(), 200);
    let token: Value = token.json().await.expect("seed User token");
    let bearer = token["access_token"].as_str().expect("seed User bearer");
    *retained_filesystem =
        Some(filesystem_restart(client, base, bearer, retained_filesystem.as_deref()).await);
    if let Some(id) = &retained_resource {
        let read = exchange_storage(
            client,
            base,
            "01a22309-c40d-7a69-be00-aafa0eda997c",
            bearer,
            "storage:databases",
            "read",
        )
        .await;
        assert_saved_resource(client, &format!("{base}/storage/databases/{id}/sql"), &read).await;
    } else {
        *retained_resource = Some(
            storage_roundtrip(client, base, "01a22309-c40d-7a69-be00-aafa0eda997c", bearer).await,
        );
    }
    assert_eq!(
        fs::read_dir(root)
            .expect("layout after resource use")
            .count(),
        3,
        "resource use must not create files outside the configured stores"
    );
}

async fn authenticate(client: &reqwest::Client, base: &str, first_start: bool) {
    let response = client
        .post(format!("{base}/idp/oauth2/token"))
        .form(&[
            ("grant_type", "password"),
            ("client_id", "01a22309-c40d-7a69-be00-aafa0eda997c"),
            ("username", "admin@local.test"),
            ("password", "password"),
            ("scope", "openid profile email"),
        ])
        .send()
        .await
        .expect("administrator sign-in");
    assert_eq!(response.status(), 200);
    let login: Value = response.json().await.expect("token JSON");
    assert_eq!(login["iss"], format!("{base}/idp"));
    let bearer = login["access_token"].as_str().expect("access token");
    for id in [
        "01a22309-c40d-71b5-b1b5-1f76efc88f46",
        "01a22309-c40d-76f8-9d1a-816e5b0fbeb6",
        "01a22309-c40d-7249-b58f-a3d2c2ee94af",
    ] {
        let response = client
            .post(format!("{base}/idp/oauth2/token"))
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", id),
                ("client_secret", "local-password"),
                ("scope", "idp.token.validate idp.user.lookup"),
                ("audience", &format!("{base}/idp")),
            ])
            .send()
            .await
            .expect("local owner service token");
        let status = response.status();
        let body = response.text().await.expect("service token response");
        assert_eq!(status, 200, "{id}: {body}");
    }
    exercise_device(client, base, bearer, first_start).await;
    let user: Value = client
        .get(format!("{base}/idp/userinfo"))
        .bearer_auth(bearer)
        .send()
        .await
        .expect("userinfo")
        .json()
        .await
        .expect("user JSON");
    assert_eq!(user["email"], "admin@local.test");
    exercise_frontends(client, base, bearer).await;
}

async fn exercise_device(client: &reqwest::Client, base: &str, bearer: &str, first_start: bool) {
    let response = client
        .post(format!("{base}/idp/oauth2/token"))
        .form(&[
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange",
            ),
            ("subject_token", bearer),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
            ("client_id", "01a22309-c40d-7a69-be00-aafa0eda997c"),
            ("resource", &format!("{base}/device")),
        ])
        .send()
        .await
        .expect("Device token exchange");
    assert_eq!(response.status(), 200);
    let token: Value = response.json().await.expect("Device token");
    let response = client
        .get(format!("{base}/device/devices"))
        .bearer_auth(token["access_token"].as_str().expect("Device bearer"))
        .send()
        .await
        .expect("Device list");
    let status = response.status();
    let body = response.text().await.expect("Device list response");
    assert_eq!(status, 200, "Device list: {body}");
    assert_eq!(
        client
            .get(format!("{base}/device/devices"))
            .send()
            .await
            .expect("unauthenticated Device list")
            .status(),
        401,
    );
    let device_bearer = token["access_token"].as_str().expect("Device bearer");
    let listed: Value = serde_json::from_str(&body).expect("Device list JSON");
    if first_start {
        assert_eq!(listed, json!([]));
        let enrollment = client
            .post(format!("{base}/device/devices/enrollments"))
            .bearer_auth(device_bearer)
            .json(&json!({
                "name": "Local HTTP device",
                "publicKey": "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                "address": "127.0.0.1:23456",
            }))
            .send()
            .await
            .expect("Device enrollment");
        let status = enrollment.status();
        let body = enrollment.text().await.expect("Device enrollment response");
        assert_eq!(status, 200, "Device enrollment: {body}");
        let enrollment: Value = serde_json::from_str(&body).expect("enrollment JSON");
        let device_id = enrollment["id"].as_str().expect("enrollment ID");
        assert_eq!(enrollment["state"], "approved");
        let devices: Value = client
            .get(format!("{base}/device/devices"))
            .bearer_auth(device_bearer)
            .send()
            .await
            .expect("approved Device list")
            .json()
            .await
            .expect("Device list JSON");
        assert!(
            devices
                .as_array()
                .expect("Device array")
                .iter()
                .any(|device| device["id"] == device_id)
        );
    } else {
        assert_eq!(listed.as_array().expect("retained Device array").len(), 1);
        assert_eq!(listed[0]["name"], "Local HTTP device");
    }
}

async fn exercise_frontends(client: &reqwest::Client, base: &str, bearer: &str) {
    for (id, redirect) in [
        (
            "01a22309-c40d-7063-af4b-122c916579d2",
            "http://localhost:5173/callback",
        ),
        (
            "01a22309-c40d-7c9e-a4a2-8780536ed7ae",
            "http://localhost:5174/callback",
        ),
    ] {
        let token = frontend_token(client, base, bearer, id, redirect).await;
        storage_roundtrip(
            client,
            base,
            id,
            token["access_token"].as_str().expect("frontend bearer"),
        )
        .await;
    }
}

async fn frontend_token(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    id: &str,
    redirect: &str,
) -> Value {
    let consent = client
        .post(format!("{base}/idp/oauth2/auth/approve-for-user"))
        .bearer_auth(bearer)
        .json(&json!({"client_id":id,"redirect_uri":redirect,"scope":"openid"}))
        .send()
        .await
        .expect("approve frontend");
    assert_eq!(consent.status(), 200, "{id}");
    let response = client.post(format!("{base}/idp/oauth2/auth")).bearer_auth(bearer).json(&json!({
        "response_type":"code", "client_id":id,"redirect_uri":redirect,"scope":"openid","state":"test-state",
        "code_challenge":"E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", "code_challenge_method":"S256"
    })).send().await.expect("authorize frontend");
    assert_eq!(response.status(), 200, "{id}");
    let authorization: Value = response.json().await.expect("authorization JSON");
    assert_eq!(authorization["state"], "test-state");
    let response = client
        .post(format!("{base}/idp/oauth2/token"))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", id),
            ("redirect_uri", redirect),
            (
                "code",
                authorization["code"].as_str().expect("authorization code"),
            ),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            ),
        ])
        .send()
        .await
        .expect("PKCE token exchange");
    assert_eq!(response.status(), 200, "{id}");
    let token: Value = response.json().await.expect("frontend token JSON");
    assert_eq!(token["iss"], format!("{base}/idp"));
    assert!(token["access_token"].is_string());
    assert!(token["id_token"].is_string());
    token
}

async fn exchange_storage(
    client: &reqwest::Client,
    base: &str,
    client_id: &str,
    bearer: &str,
    resource: &str,
    action: &str,
) -> String {
    let details = json!([{"type":"storage","actions":[action]}]).to_string();
    exchange_token(client, base, client_id, bearer, resource, Some(&details)).await
}

async fn exchange_token(
    client: &reqwest::Client,
    base: &str,
    client_id: &str,
    bearer: &str,
    resource: &str,
    details: Option<&str>,
) -> String {
    let mut form = vec![
        (
            "grant_type",
            "urn:ietf:params:oauth:grant-type:token-exchange",
        ),
        ("subject_token", bearer),
        (
            "subject_token_type",
            "urn:ietf:params:oauth:token-type:access_token",
        ),
        ("client_id", client_id),
        ("resource", resource),
    ];
    if let Some(details) = details {
        form.push(("authorization_details", details));
    }
    let response = client
        .post(format!("{base}/idp/oauth2/token"))
        .form(&form)
        .send()
        .await
        .expect("Storage token exchange");
    let status = response.status();
    let body = response.text().await.expect("Storage token response");
    assert_eq!(status, 200, "{client_id} Storage exchange: {body}");
    let token: Value = serde_json::from_str(&body).expect("Storage token JSON");
    token["access_token"]
        .as_str()
        .expect("Storage bearer")
        .to_owned()
}

async fn storage_roundtrip(
    client: &reqwest::Client,
    base: &str,
    client_id: &str,
    bearer: &str,
) -> String {
    let write = exchange_storage(
        client,
        base,
        client_id,
        bearer,
        "storage:databases",
        "write",
    )
    .await;
    let response = client
        .post(format!("{base}/storage/databases"))
        .bearer_auth(&write)
        .json(&json!({"name":"Local HTTP roundtrip"}))
        .send()
        .await
        .expect("Storage create");
    let status = response.status();
    let body = response.text().await.expect("Storage create response");
    assert_eq!(status, 201, "{client_id} Storage create: {body}");
    let resource: Value = serde_json::from_str(&body).expect("Storage resource JSON");
    let id = resource["id"].as_str().expect("Storage resource ID");

    let url = format!("{base}/storage/databases/{id}/sql");
    let response = client.post(&url).bearer_auth(&write).json(&json!({"statements":[
        {"sql":"CREATE TABLE notes (id TEXT PRIMARY KEY, value TEXT NOT NULL)","params":[]},
        {"sql":"INSERT INTO notes (id, value) VALUES (?, ?)","params":[{"type":"text","value":"note"},{"type":"text","value":"saved"}]}
    ]})).send().await.expect("Storage SQL write");
    let status = response.status();
    let body = response.text().await.expect("Storage write response");
    assert_eq!(status, 200, "Storage write: {body}");
    let read = exchange_storage(client, base, client_id, bearer, "storage:databases", "read").await;
    assert_saved_resource(client, &url, &read).await;
    let response = client
        .post(&url)
        .bearer_auth(&read)
        .json(&json!({"statements":[
            {"sql":"DELETE FROM notes","params":[]}
        ]}))
        .send()
        .await
        .expect("read-only write denial");
    assert_eq!(response.status(), 403);
    id.to_owned()
}

async fn filesystem_restart(
    client: &reqwest::Client,
    base: &str,
    bearer: &str,
    retained: Option<&str>,
) -> String {
    let id = if let Some(id) = retained {
        id.to_owned()
    } else {
        let write = exchange_storage(
            client,
            base,
            "01a22309-c40d-7a69-be00-aafa0eda997c",
            bearer,
            "storage:filesystems",
            "write",
        )
        .await;
        let response = client
            .post(format!("{base}/storage/filesystems"))
            .bearer_auth(&write)
            .json(&json!({"name":"Retained filesystem"}))
            .send()
            .await
            .expect("create filesystem");
        assert_eq!(response.status(), 201);
        let resource: Value = response.json().await.expect("filesystem resource");
        let id = resource["id"].as_str().expect("filesystem ID").to_owned();
        let response = client
            .put(format!("{base}/storage/filesystems/{id}/residency"))
            .bearer_auth(write)
            .json(&json!({"mode":"passthrough"}))
            .send()
            .await
            .expect("persist filesystem residency");
        assert_eq!(response.status(), 204);
        id
    };
    let read = exchange_storage(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        bearer,
        "storage:filesystems",
        "read",
    )
    .await;
    let response = client
        .get(format!("{base}/storage/filesystems/{id}"))
        .bearer_auth(&read)
        .send()
        .await
        .expect("retained filesystem");
    assert_eq!(response.status(), 200);
    let resource: Value = response.json().await.expect("filesystem detail");
    assert_eq!(resource["name"], "Retained filesystem");
    let response = client
        .get(format!("{base}/storage/filesystems/{id}/residency"))
        .bearer_auth(read)
        .send()
        .await
        .expect("retained residency");
    assert_eq!(response.status(), 200);
    let residency: Value = response.json().await.expect("filesystem residency");
    assert_eq!(residency["mode"], "passthrough");
    id
}

async fn assert_saved_resource(client: &reqwest::Client, url: &str, read: &str) {
    let response = client
        .post(url)
        .bearer_auth(read)
        .json(&json!({"statements":[
            {"sql":"SELECT value FROM notes WHERE id = ?","params":[{"type":"text","value":"note"}]}
        ]}))
        .send()
        .await
        .expect("Storage SQL read");
    let status = response.status();
    let body = response.text().await.expect("Storage read response");
    assert_eq!(status, 200, "Storage read: {body}");
    let result: Value = serde_json::from_str(&body).expect("Storage read JSON");
    assert_eq!(
        result["results"][0]["rows"],
        json!([[{"type":"text","value":"saved"}]])
    );
    let response = client
        .post(url)
        .bearer_auth(read)
        .json(&json!({"statements":[
            {"sql":"SELECT value FROM \"idp-private-keys\"","params":[]}
        ]}))
        .send()
        .await
        .expect("private key isolation check");
    assert_eq!(
        response.status(),
        400,
        "resource SQL must not expose owner private keys"
    );
}

#[path = "composition/account_security.rs"]
mod account_security;

fn password_grant(client: &Client, base: &str) -> RequestBuilder {
    client.post(format!("{base}/idp/oauth2/token")).form(&[
        ("grant_type", "password"),
        ("client_id", "01a22309-c40d-7a69-be00-aafa0eda997c"),
        ("username", "retained-user"),
        ("password", "retained-password"),
        ("scope", "openid"),
    ])
}

#[tokio::test]
async fn lost_secret_recovery_keeps_accounts_and_rejects_earlier_tokens() {
    let root = tempfile::tempdir().expect("deployment");
    let seed = tempfile::NamedTempFile::new().expect("seed file");
    fs::write(
        seed.path(),
        br#"{"users":[{"username":"retained-user","password":"retained-password"}]}"#,
    )
    .expect("write seed");
    let port = TcpListener::bind("127.0.0.1:0")
        .expect("available port")
        .local_addr()
        .expect("address")
        .port();
    let base = format!("http://127.0.0.1:{port}");
    let userinfo = |client: &Client, token: &str| {
        client
            .get(format!("{base}/idp/userinfo"))
            .bearer_auth(token)
    };

    let (server, client, _) = start_seeded(root.path(), port, &base, Some(seed.path())).await;
    let login = response_json(password_grant(&client, &base)).await;
    let old = login["access_token"].as_str().expect("access token");
    let subject = response_json(userinfo(&client, old)).await["sub"].clone();
    drop(server);

    fs::remove_file(root.path().join(idp_server::SIGNING_SECRET)).expect("lose secret");
    idp_server::replace_lost_signing_secret(
        &idp_server::SigningDeployment::local(root.path(), None).expect("signing deployment"),
        "of:local",
    )
    .await
    .expect("recover signing");

    // This start has no seed, so only the retained account can sign in.
    let (server, client, _) = start_seeded(root.path(), port, &base, None).await;
    assert_status(userinfo(&client, old), StatusCode::UNAUTHORIZED).await;
    let login = response_json(password_grant(&client, &base)).await;
    let new = login["access_token"].as_str().expect("access token");
    assert_eq!(response_json(userinfo(&client, new)).await["sub"], subject);
    drop(server);
}

#[path = "composition/device_lifecycle.rs"]
mod device_lifecycle;

struct OwnerFixture {
    server: JoinHandle<()>,
    _root: tempfile::TempDir,
    base: String,
    client: Client,
    management: ManagementService<DbPermissionRepo, DbRoleRepo>,
}

impl Drop for OwnerFixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl OwnerFixture {
    async fn start() -> Self {
        let root = tempfile::tempdir().expect("fresh owner data");
        let shared = db::EmbeddedDatabase::open(root.path())
            .await
            .expect("fresh database");
        let database = Arc::new(shared.database.clone());
        let listener = AsyncTcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind owner routes");
        let address = listener.local_addr().expect("listener address");
        let base = format!("http://{address}");
        let idp_base = format!("{base}/idp");
        let device_base = format!("{base}/device");
        let storage_base = format!("{base}/storage");
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("owner HTTP client");
        let (idp, management_application_id) =
            idp_server::build_seeded_router_with_management_application(
                root.path(),
                &idp_base,
                "http://localhost:5173",
                &["http://localhost:5174"],
                Some(Arc::clone(&database)),
                Some(shared.storage()),
                &[
                    ("other-user".into(), "other-password".into()),
                    ("restricted-user".into(), "restricted-password".into()),
                ],
            )
            .await
            .expect("IdP owner");
        let management_application_id =
            management_application_id.expect("seeded Management Application");
        let device = device_server::build_local_router(
            root.path(),
            address.port(),
            &idp_base,
            Some(Arc::clone(&database)),
            Some(client.clone()),
        )
        .await
        .expect("Device owner");
        let replica_root = root.path().join("replicas");
        fs::create_dir(&replica_root).expect("test Replica root");
        let storage = storage_server::build_local_runtime_with_management(
            root.path(),
            &replica_root,
            &idp_base,
            &device_base,
            Some(Arc::clone(&database)),
            Some(shared.storage()),
            Some(client.clone()),
            management_application_id,
        )
        .await
        .expect("Storage owner");
        let management = management_server::build_local_router(
            root.path(),
            address.port(),
            &idp_base,
            Some(database),
            Some(client.clone()),
        )
        .await
        .expect("Management owner");
        let router = unified_server::compose_router(idp, management, device, storage.router());
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.expect("serve owners");
        });

        Self {
            server,
            _root: root,
            base,
            client,
            management: ManagementService::new(
                DbPermissionRepo::new(shared.client()),
                DbRoleRepo::new(shared.client()),
            ),
        }
    }

    async fn sign_in(&self, username: &str, password: &str) -> String {
        let url = format!("{}/idp/oauth2/token", self.base);
        let client = &self.client;
        let response = client
            .post(url)
            .form(&[
                ("grant_type", "password"),
                ("client_id", "01a22309-c40d-7a69-be00-aafa0eda997c"),
                ("username", username),
                ("password", password),
                ("scope", "openid"),
            ])
            .send()
            .await
            .expect("password request");
        assert_eq!(response.status(), 200);
        response.json::<Value>().await.expect("login token")["access_token"]
            .as_str()
            .expect("login bearer")
            .to_owned()
    }

    async fn subject(&self, token: &str) -> Id {
        response_json(
            self.client
                .get(format!("{}/idp/userinfo", self.base))
                .bearer_auth(token),
        )
        .await["sub"]
            .as_str()
            .expect("User subject")
            .parse()
            .expect("User ID")
    }
}

#[tokio::test]
async fn unified_routes_are_published_only_under_their_owner_prefixes() {
    let fixture = OwnerFixture::start().await;
    let OwnerFixture { base, client, .. } = &fixture;
    for (owner, route, method) in [
        ("idp", "/.well-known/openid-configuration", "get"),
        ("device", "/devices/{id}", "patch"),
        ("management", "/permissions/evaluate", "post"),
        ("storage", "/databases", "get"),
    ] {
        let contract = response_json(client.get(format!("{base}/{owner}/openapi.json"))).await;
        assert!(
            contract["paths"][route][method]["operationId"].is_string(),
            "{owner} OpenAPI must publish {method} {route}"
        );
    }
    let evaluation = json!({
        "requestId": Id::now_v7(),
        "subject": {"type": "user", "id": Id::now_v7()},
        "action": IdentityAction::DevicesRename,
        "target": {"scope": "installation", "resource": {"type": "device", "id": Id::now_v7()}},
    });
    for (owner, status) in [
        ("management", StatusCode::UNAUTHORIZED),
        ("device", StatusCode::NOT_FOUND),
    ] {
        assert_status(
            client
                .post(format!("{base}/{owner}/permissions/evaluate"))
                .json(&evaluation),
            status,
        )
        .await;
    }
    for path in [
        "/unknown/health",
        "/management/devices",
        "/storage/.well-known/openid-configuration",
    ] {
        assert_status(client.get(format!("{base}{path}")), StatusCode::NOT_FOUND).await;
    }
}

#[tokio::test]
async fn device_administration_rename_requires_device_audience_and_exact_grant() {
    let fixture = OwnerFixture::start().await;
    let OwnerFixture {
        base,
        client,
        management,
        ..
    } = &fixture;
    let device_base = format!("{base}/device");
    let admin_login = fixture.sign_in("admin@local.test", "password").await;
    exercise_device(client, base, &admin_login, true).await;
    let admin_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin_login,
        &device_base,
        None,
    )
    .await;
    let devices = || {
        client
            .get(format!("{device_base}/devices"))
            .bearer_auth(&admin_token)
    };
    let listed = response_json(devices()).await;
    let device_id = listed[0]["id"].as_str().expect("approved Device ID");
    let device_url = format!("{device_base}/devices/{device_id}");
    let restricted_login = fixture
        .sign_in("restricted-user", "restricted-password")
        .await;
    let restricted_user = fixture.subject(&restricted_login).await;
    let restricted_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &restricted_login,
        &device_base,
        None,
    )
    .await;
    let rename = |token: &str| {
        client
            .patch(&device_url)
            .bearer_auth(token)
            .json(&json!({"name": "Renamed Device"}))
    };
    assert_status(rename(&restricted_token), StatusCode::FORBIDDEN).await;
    assert_eq!(response_json(devices()).await, listed);
    grant(
        management,
        INSTALLATION_POLICY_ID,
        restricted_user,
        "rename-fixture",
        &[IdentityAction::DevicesRename.permission()],
    )
    .await;
    let idp_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &restricted_login,
        &format!("{base}/idp"),
        None,
    )
    .await;
    assert_status(rename(&idp_token), StatusCode::UNAUTHORIZED).await;
    assert_eq!(response_json(devices()).await, listed);
    let renamed = response_json(rename(&restricted_token)).await;
    assert_eq!(renamed["id"], device_id);
    assert_eq!(renamed["name"], "Renamed Device");
}

#[tokio::test]
async fn device_administration_policy_read_and_update_require_separate_grants() {
    let fixture = OwnerFixture::start().await;
    let OwnerFixture {
        base,
        client,
        management,
        ..
    } = &fixture;
    let device_base = format!("{base}/device");
    let admin_login = fixture.sign_in("admin@local.test", "password").await;
    let admin_token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &admin_login,
        &device_base,
        None,
    )
    .await;
    exercise_device(client, base, &admin_login, true).await;
    let list = response_json(
        client
            .get(format!("{device_base}/devices"))
            .bearer_auth(&admin_token),
    )
    .await;
    let id = list[0]["id"].as_str().expect("approved Device ID");
    let url = format!("{device_base}/devices/{id}/restriction");
    let restricted_login = fixture
        .sign_in("restricted-user", "restricted-password")
        .await;
    let restricted_user = fixture.subject(&restricted_login).await;
    let token = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &restricted_login,
        &device_base,
        None,
    )
    .await;
    let read = || client.get(&url).bearer_auth(&token);
    let update = |allowed| {
        client
            .put(&url)
            .bearer_auth(&token)
            .json(&json!({ "adminAllowed": allowed }))
    };

    assert_status(read(), StatusCode::FORBIDDEN).await;
    assert_status(update(true), StatusCode::FORBIDDEN).await;
    grant(
        management,
        INSTALLATION_POLICY_ID,
        restricted_user,
        "device-policy-write-fixture",
        &[IdentityAction::DeviceRestrictionsUpdate.permission()],
    )
    .await;
    assert_status(update(false), StatusCode::NO_CONTENT).await;
    assert_status(read(), StatusCode::FORBIDDEN).await;
    grant(
        management,
        INSTALLATION_POLICY_ID,
        restricted_user,
        "device-policy-read-fixture",
        &[IdentityAction::DeviceRestrictionsRead.permission()],
    )
    .await;
    assert_eq!(
        response_json(read()).await,
        json!({ "adminAllowed": false })
    );
    assert_status(update(true), StatusCode::NO_CONTENT).await;
    assert_eq!(response_json(read()).await, json!({ "adminAllowed": true }));

    let idp = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &restricted_login,
        &format!("{base}/idp"),
        None,
    )
    .await;
    assert_status(
        client
            .put(&url)
            .bearer_auth(idp)
            .json(&json!({ "adminAllowed": false })),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    assert_eq!(response_json(read()).await, json!({ "adminAllowed": true }));
}

async fn assert_status(request: RequestBuilder, expected: StatusCode) {
    let response = request.send().await.expect("owner HTTP response");
    let status = response.status();
    let url = response.url().to_string();
    assert_eq!(
        status,
        expected,
        "{url}: {}",
        response.text().await.expect("response body")
    );
}

async fn response_json(request: RequestBuilder) -> Value {
    let response = request.send().await.expect("owner HTTP response");
    let status = response.status();
    let url = response.url().to_string();
    let body = response.text().await.expect("response body");
    assert!(status.is_success(), "{url}: {status} {body}");
    serde_json::from_str(&body).expect("owner JSON response")
}

async fn grant(
    management: &ManagementService<DbPermissionRepo, DbRoleRepo>,
    scope: Id,
    user: Id,
    role_name: &str,
    permissions: &[&str],
) {
    let scope = if scope == INSTALLATION_POLICY_ID {
        management
            .installation_policy_application()
            .await
            .expect("fixture Installation policy application")
    } else {
        scope
    };
    let role = management
        .create_role(scope, role_name, None)
        .await
        .expect("fixture role");
    let existing = management
        .list_permissions(scope, 0, 100)
        .await
        .expect("fixture permissions");
    for name in permissions {
        let id = match existing.iter().find(|permission| permission.name == *name) {
            Some(permission) => permission.id,
            None => {
                management
                    .create_permission(scope, name, None)
                    .await
                    .expect("fixture permission")
                    .id
            }
        };
        management
            .add_permission_to_role(scope, role.id, id)
            .await
            .expect("fixture permission assignment");
    }
    management
        .add_role_to_user(scope, user, role.id)
        .await
        .expect("fixture role assignment");
}

#[tokio::test]
async fn rotation_rejects_existing_idp_and_device_sessions_immediately() {
    let fixture = OwnerFixture::start().await;
    let base = &fixture.base;
    let client = &fixture.client;
    let login = fixture.sign_in("admin@local.test", "password").await;
    let user = fixture.subject(&login).await;
    grant(
        &fixture.management,
        INSTALLATION_POLICY_ID,
        user,
        "rotate signing key",
        &[IdentityAction::KeysRotate.permission()],
    )
    .await;
    let idp = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &login,
        &format!("{base}/idp"),
        None,
    )
    .await;
    let device = exchange_token(
        client,
        base,
        "01a22309-c40d-7a69-be00-aafa0eda997c",
        &login,
        &format!("{base}/device"),
        None,
    )
    .await;
    let devices = || {
        client
            .get(format!("{base}/device/devices"))
            .bearer_auth(&device)
    };
    assert_status(devices(), StatusCode::OK).await;
    let jwks = || client.get(format!("{base}/idp/.well-known/jwks.json"));
    let old = response_json(jwks()).await;
    let new = response_json(
        client
            .post(format!("{base}/idp/issuer-keys/rotate"))
            .bearer_auth(idp),
    )
    .await;
    assert_ne!(old["keys"][0]["kid"], new["kid"]);
    assert_eq!(response_json(jwks()).await["keys"], json!([new]));
    assert_status(devices(), StatusCode::UNAUTHORIZED).await;
    assert_status(
        client
            .get(format!("{base}/idp/userinfo"))
            .bearer_auth(login),
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let next = fixture.sign_in("admin@local.test", "password").await;
    assert_eq!(fixture.subject(&next).await, user);
}

async fn start_seeded(
    root: &Path,
    port: u16,
    base: &str,
    seed: Option<&Path>,
) -> (Server, Client, Duration) {
    let start = Instant::now();
    let mut command = Command::new(env!("CARGO_BIN_EXE_unified-server"));
    command.args(["seeded", "--data-dir"]).arg(root).args([
        "--port",
        &port.to_string(),
        "--origin",
        "http://localhost:5173",
    ]);
    if let Some(seed) = seed {
        command.arg("--seed").arg(seed);
    }
    let mut server = Server(
        command
            .stdout(Stdio::null())
            .spawn()
            .expect("start local server"),
    );
    let client = loop {
        assert!(
            server.0.try_wait().expect("child status").is_none(),
            "server exited"
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "startup exceeded three seconds"
        );
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .expect("HTTP client");
        if client
            .get(format!("{base}/idp/health"))
            .timeout(Duration::from_millis(200))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            let elapsed = start.elapsed();
            assert!(
                elapsed < Duration::from_secs(3),
                "startup exceeded three seconds: {elapsed:?}"
            );

            break client;
        }
        sleep(Duration::from_millis(20)).await;
    };
    (server, client, start.elapsed())
}

#[tokio::test]
async fn copied_installation_processes_accept_each_others_tokens() {
    let first = tempfile::tempdir().expect("first deployment");
    let second = tempfile::tempdir().expect("second deployment");
    let port = TcpListener::bind("127.0.0.1:0")
        .expect("available port")
        .local_addr()
        .expect("address")
        .port();
    let base = format!("http://127.0.0.1:{port}");
    let mut previous: Option<String> = None;
    let mut keys = None;
    for (index, root) in [first.path(), second.path(), first.path()]
        .into_iter()
        .enumerate()
    {
        let (server, client, _) = start_seeded(root, port, &base, None).await;
        let current = response_json(client.get(format!("{base}/idp/.well-known/jwks.json"))).await;
        if let Some(expected) = keys.as_ref() {
            assert_eq!(&current, expected);
        }
        keys = Some(current);
        if let Some(token) = previous {
            assert_status(
                client
                    .get(format!("{base}/idp/userinfo"))
                    .bearer_auth(token),
                StatusCode::OK,
            )
            .await;
        }
        let login = response_json(client.post(format!("{base}/idp/oauth2/token")).form(&[
            ("grant_type", "password"),
            ("client_id", "01a22309-c40d-7a69-be00-aafa0eda997c"),
            ("username", "admin@local.test"),
            ("password", "password"),
            ("scope", "openid"),
        ]))
        .await;
        previous = Some(
            login["access_token"]
                .as_str()
                .expect("access token")
                .to_owned(),
        );
        drop(server);
        if index == 0 {
            let copied = Command::new("cp")
                .arg("-a")
                .arg(first.path().join("."))
                .arg(second.path())
                .status()
                .expect("copy stopped Installation data");
            assert!(copied.success());
        }
    }
}
