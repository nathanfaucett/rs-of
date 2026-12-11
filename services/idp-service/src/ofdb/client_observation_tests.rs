use std::{path::PathBuf, sync::Arc, time::Duration};

use chrono::Utc;
use of_model::id::Id;
use of_model::idp::contract::client_profile::ClientProfile;
use of_model::idp::contract::client_type::ClientType;
use of_model::idp::contract::grant_type::GrantType;
use of_model::idp::contract::token_endpoint_auth_method::TokenEndpointAuthMethod;
use of_model::idp::model::client::Client;
use ofdb_sql::{Client as SqlClient, Database, Statement};
use tokio::{sync::oneshot, task::JoinHandle};

use crate::{
    ofdb::DbKeyRepo,
    repo::{client_repo::ClientRepo, key_service::KeyService},
};

use super::super::insert::{generated_id, generated_insert};
use super::{ClientRow, DbClientRepo, local_verifier_insert, tests::TestPrivateKeyRepo};

struct Fixture {
    directory: PathBuf,
    database: Database,
    repo: DbClientRepo<TestPrivateKeyRepo>,
    client: Client,
    stop: Option<oneshot::Sender<()>>,
    server: JoinHandle<()>,
}

impl Fixture {
    async fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("client-observation-{}", Id::now_v7()));
        std::fs::create_dir(&directory).expect("isolated observation directory");
        let database =
            Database::open(directory.join("identity.redb")).expect("native observation database");
        crate::ofdb::up(&database.client())
            .await
            .expect("Identity schema");
        let now = Utc::now();
        let client = Client {
            id: Id::nil(),
            application_id: Id::now_v7(),
            client_id: "observation-client".into(),
            client_secret_hash: "first-local-verifier".into(),
            client_id_issued_at: None,
            client_secret_expires_at: None,
            client_name: "Observation".into(),
            client_uri: "https://app.example".into(),
            redirect_uris: vec![],
            client_type: ClientType::Confidential,
            profile: ClientProfile::Web,
            token_endpoint_auth_method: TokenEndpointAuthMethod::ClientSecretPost,
            allowed_grant_types: vec![GrantType::ClientCredentials],
            response_types: vec![],
            allowed_scopes: vec![],
            allowed_audiences: vec![],
            logo_uri: None,
            contacts: vec![],
            terms_of_service_uri: None,
            policy_uri: None,
            software_statement: None,
            software_id: None,
            software_version: None,
            created_at: now,
            updated_at: now,
        };
        let local = database.client();
        let client = insert(&local, client).await;
        let socket = directory.join("sql.sock");
        let (stop, stopped) = oneshot::channel();
        let serving_database = database.clone();
        let serving_socket = socket.clone();
        let server = tokio::spawn(async move {
            serving_database
                .serve_unix(serving_socket, async {
                    let _ = stopped.await;
                })
                .await
                .expect("SQL server");
        });
        let remote = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(remote) = SqlClient::connect_unix(&socket).await {
                    break remote;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("bounded local SQL listener startup")
        .with_deadline(Duration::from_secs(5));
        let keys = Arc::new(KeyService::new(
            DbKeyRepo::new(remote.clone()),
            TestPrivateKeyRepo::default(),
            "client-observation",
        ));
        Self {
            directory,
            database,
            repo: DbClientRepo::new(remote, keys),
            client,
            stop: Some(stop),
            server,
        }
    }

    async fn sql(&self, sql: &str) {
        tokio::time::timeout(
            Duration::from_secs(5),
            self.database.client().execute_sql(sql, None),
        )
        .await
        .expect("native admission released after lookup")
        .expect("fixture SQL mutation");
    }

    async fn finish(mut self) {
        let _ = self.stop.take().expect("server shutdown sender").send(());
        (&mut self.server).await.expect("SQL server shutdown");
    }
}

async fn insert(sql_client: &SqlClient, client: Client) -> Client {
    let revision = Id::now_v7();
    let mut metadata = ClientRow::from(&client);
    metadata.secret_revision = Some(revision);
    let results = sql_client
        .execute(vec![Statement::Query(generated_insert(
            "clients",
            metadata.into(),
            true,
        ))])
        .await
        .expect("insert fixture client");
    let client = Client {
        id: generated_id(&results).expect("fixture client ID"),
        ..client
    };
    sql_client
        .execute(vec![Statement::Query(local_verifier_insert(
            &client, revision,
        ))])
        .await
        .expect("insert fixture credential");
    client
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
        std::fs::remove_dir_all(&self.directory).expect("remove owned observation fixture");
    }
}

#[tokio::test]
async fn client_lookups_use_the_public_sql_facade() {
    let fixture = Fixture::new().await;
    let client = fixture
        .repo
        .find_client_by_client_id(&fixture.client.client_id)
        .await
        .expect("current client observation")
        .expect("live client");
    assert_eq!(client.client_secret_hash, "first-local-verifier");

    let by_id = fixture
        .repo
        .find_client_by_id(fixture.client.id)
        .await
        .expect("by-ID observation")
        .expect("live client");
    assert_eq!(by_id.client_secret_hash, "first-local-verifier");

    let metadata = fixture
        .repo
        .find_client_registration(&fixture.client.client_id)
        .await
        .expect("metadata observation")
        .expect("live registration");
    assert_eq!(metadata.client_secret_hash, "");
    fixture.finish().await;
}

#[tokio::test]
async fn each_lookup_observes_current_matching_missing_and_rotated_credentials() {
    let fixture = Fixture::new().await;
    let first = fixture
        .repo
        .find_client_by_id(fixture.client.id)
        .await
        .expect("initial observation")
        .expect("client");
    assert_eq!(first.client_secret_hash, "first-local-verifier");
    let revision = Id::now_v7();
    fixture
        .sql(&format!(
            "UPDATE clients SET secret_revision = CAST('{revision}' AS UUID)"
        ))
        .await;
    let mismatched = fixture
        .repo
        .find_client_by_client_id(&fixture.client.client_id)
        .await
        .expect("learned public revision")
        .expect("metadata remains");
    assert_eq!(mismatched.client_secret_hash, "");
    fixture
        .sql(&format!(
            "UPDATE local_client_secret_verifiers SET secret_revision = CAST('{revision}' AS UUID), secret_hash = 'new-local-verifier'"
        ))
        .await;
    let matching = fixture
        .repo
        .find_client_by_id(fixture.client.id)
        .await
        .expect("new matching local revision")
        .expect("client");
    assert_eq!(matching.client_secret_hash, "new-local-verifier");
    fixture
        .sql("DELETE FROM local_client_secret_verifiers")
        .await;
    let missing = fixture
        .repo
        .find_client_by_id(fixture.client.id)
        .await
        .expect("missing credential preserves metadata")
        .expect("client");
    assert_eq!(missing.client_secret_hash, "");
    fixture.finish().await;
}

#[tokio::test]
async fn metadata_lookup_needs_no_local_credential_storage() {
    let fixture = Fixture::new().await;
    fixture
        .sql("DROP TABLE local_client_secret_verifiers")
        .await;
    let metadata = fixture
        .repo
        .find_client_registration(&fixture.client.client_id)
        .await
        .expect("metadata-only observation")
        .expect("registration remains");
    assert_eq!(metadata.client_secret_hash, "");
    fixture
        .repo
        .find_client_by_id(fixture.client.id)
        .await
        .unwrap_err();
    fixture
        .sql("UPDATE clients SET client_name = 'still writable'")
        .await;
    fixture.finish().await;
}

#[tokio::test]
async fn next_lookup_observes_client_revocation() {
    let fixture = Fixture::new().await;
    assert!(
        fixture
            .repo
            .find_client_by_id(fixture.client.id)
            .await
            .expect("initial observation")
            .is_some()
    );
    fixture.sql("UPDATE clients SET revoked_at = 1").await;
    assert!(
        fixture
            .repo
            .find_client_by_client_id(&fixture.client.client_id)
            .await
            .expect("revocation observed")
            .is_none()
    );
    assert!(
        fixture
            .repo
            .find_client_registration(&fixture.client.client_id)
            .await
            .expect("metadata observes revocation")
            .is_none()
    );
    fixture.finish().await;
}

#[tokio::test]
async fn client_list_applies_pagination_through_the_public_sql_facade() {
    let fixture = Fixture::new().await;
    let mut second = fixture.client.clone();
    second.client_id = "second-client".into();
    let sql_client = fixture.database.client();
    insert(&sql_client, second).await;
    let listed = fixture.repo.list_clients(0, 2).await.expect("initial page");
    assert_eq!(listed.len(), 2);
    let selected = listed[1].id;
    let page = fixture.repo.list_clients(1, 1).await.expect("second page");
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, selected);
    assert_eq!(page[0].client_secret_hash, "first-local-verifier");
    fixture.finish().await;
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "transaction is intentionally held while the lookup times out"
)]
async fn cancelled_admission_does_not_prevent_a_fresh_lookup() {
    let fixture = Fixture::new().await;
    let held = fixture
        .database
        .client()
        .transaction()
        .await
        .expect("hold a public SQL transaction");
    tokio::time::timeout(
        Duration::from_millis(20),
        fixture.repo.find_client_by_id(fixture.client.id),
    )
    .await
    .unwrap_err();
    held.rollback()
        .await
        .expect("release public SQL transaction");
    let client = fixture
        .repo
        .find_client_by_id(fixture.client.id)
        .await
        .expect("fresh lookup after cancelled admission")
        .expect("live client");
    assert_eq!(client.client_secret_hash, "first-local-verifier");
    fixture.finish().await;
}
