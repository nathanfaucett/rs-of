#![cfg(all(any(feature = "in-memory", feature = "redb"), feature = "sql"))]

use core::future::pending;
#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
use std::fs;
#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
use std::path::Path;
use std::time::Duration;

use futures::executor::block_on;
use ofdb_sql::{
    Database, FromRow, FromRowError, QueryParams, Row, SqlTranslator, Statement, TranslateError,
    Translator, Value,
};

#[cfg(feature = "in-memory")]
#[test]
fn embedded_client_owns_shared_storage_without_tokio() {
    block_on(async {
        let database = Database::in_memory();
        let client = database.client();
        drop(database);

        client
            .execute_sql("CREATE TABLE items (id UUID PRIMARY KEY)", None)
            .await
            .expect("execute without Tokio runtime");
        let rows = client
            .translate_and_execute("SELECT id FROM items", &SqlTranslator)
            .await
            .expect("translate and execute through client");
        assert_eq!(rows.len(), 1);

        let clone = client.clone();
        clone.execute(Vec::new()).await.unwrap_err();
    });
}

#[cfg(all(feature = "in-memory", feature = "sql"))]
#[derive(Debug, PartialEq, Eq)]
struct NamedRow(String);

#[cfg(all(feature = "in-memory", feature = "sql"))]
impl FromRow for NamedRow {
    fn from_row(row: &Row, columns: &[&str]) -> Result<Self, FromRowError> {
        let value = ofdb_sql::decode::<String>(ofdb_sql::value(row, columns, "name")?, "name")?;
        Ok(Self(value))
    }
}

#[cfg(all(feature = "in-memory", feature = "sql"))]
#[test]
fn embedded_client_exposes_generic_translator_helpers() {
    block_on(async {
        let database = Database::in_memory();
        let client = database.client();
        let shared = database.client();
        client
            .translate_and_execute(
                "CREATE TABLE names (id UUID PRIMARY KEY, name TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("create table through generic helper");
        let params = QueryParams::Positional(vec![Value::from("Ada")]);
        client
            .translate_and_execute_with_params(
                "INSERT INTO names (name) VALUES ($1)",
                Some(&params),
                &SqlTranslator,
            )
            .await
            .expect("execute parameterized statement through client");
        let names = shared
            .translate_and_select::<_, NamedRow>("SELECT name FROM names", &SqlTranslator)
            .await
            .expect("second client sees first client's write");
        assert_eq!(names, vec![NamedRow("Ada".to_owned())]);
    });
}

#[cfg(feature = "redb")]
#[test]
fn redb_client_survives_database_drop_and_persists_data() {
    block_on(async {
        let directory = tempfile::tempdir().expect("create temporary directory");
        let path = directory.path().join("embedded.redb");
        let client = {
            let database = Database::open(&path).expect("open embedded database");
            let client = database.client();
            client
                .execute_sql("CREATE TABLE names (id UUID PRIMARY KEY, name TEXT)", None)
                .await
                .expect("create table through embedded client");
            client
                .execute_sql("INSERT INTO names (name) VALUES ('Ada')", None)
                .await
                .expect("insert through embedded client");
            client
        };
        let results = client
            .execute_sql("SELECT name FROM names", None)
            .await
            .expect("query after dropping database handle");
        assert_eq!(results[0].rows, vec![Row::from(["Ada"])]);
        drop(client);

        let reopened = Database::open(&path).expect("reopen persistent database");
        let results = reopened
            .client()
            .execute_sql("SELECT name FROM names", None)
            .await
            .expect("query persisted row");
        assert_eq!(results[0].rows, vec![Row::from(["Ada"])]);
    });
}

#[cfg(all(feature = "in-memory", feature = "sql"))]
struct PendingTranslator;

#[cfg(all(feature = "in-memory", feature = "sql"))]
impl Translator for PendingTranslator {
    fn translate_with_params(
        &self,
        _query: &str,
        _params: Option<&QueryParams>,
    ) -> impl Future<Output = Result<Vec<Statement>, TranslateError>> {
        pending()
    }
}

#[cfg(all(feature = "in-memory", feature = "sql"))]
#[tokio::test]
async fn deadline_covers_translation_and_is_independent_per_clone() {
    let database = Database::in_memory();
    let base = database.client();
    let timed = base.clone().with_deadline(Duration::from_millis(1));
    let error = timed
        .translate_and_execute("pending", &PendingTranslator)
        .await
        .expect_err("pending translation must time out");
    assert_eq!(error.kind, ofdb_sql::ErrorKind::Timeout);
    base.execute_sql("CREATE TABLE independent (id UUID PRIMARY KEY)", None)
        .await
        .expect("untimed clone keeps its independent deadline");
}

#[cfg(feature = "in-memory")]
#[test]
fn embedded_client_debug_does_not_show_database_data() {
    let client = Database::in_memory().client();
    assert!(format!("{client:?}").contains("Embedded"));
}

#[cfg(feature = "in-memory")]
#[test]
fn explicit_uuid_primary_keys_are_rejected_in_all_insert_forms() {
    use ofdb_sql::{Query, QueryInsert, Uuid};
    use query::{QueryInsertValue, QueryInsertValues};

    block_on(async {
        let client = Database::in_memory().client();
        client
            .execute_sql("CREATE TABLE generated (id UUID PRIMARY KEY)", None)
            .await
            .expect("create table");
        for id in [
            "018f0f8e-7b6d-5c4a-8f12-123456789abc",
            "018f0f8e-7b6d-7c4a-8f12-123456789abc",
        ] {
            let literal = format!("INSERT INTO generated VALUES (CAST('{id}' AS UUID))");
            assert_generated_only(
                &client
                    .execute_sql(&literal, None)
                    .await
                    .expect_err("literal key"),
            );
            let value = Value::Uuid(Uuid::parse_str(id).expect("valid UUID"));
            let params = QueryParams::Positional(vec![value.clone()]);
            assert_generated_only(
                &client
                    .execute_sql("INSERT INTO generated VALUES ($1)", Some(&params))
                    .await
                    .expect_err("bound key"),
            );
            for query in [
                Query::Insert(QueryInsert {
                    table: "generated".into(),
                    row: Row::new(vec![value.clone()]),
                    returning: None,
                }),
                Query::InsertValues(QueryInsertValues {
                    table: "generated".into(),
                    columns: vec!["id".into()],
                    rows: vec![vec![QueryInsertValue::Value(value)]],
                    returning: None,
                    on_conflict_do_nothing: None,
                    on_conflict_do_update: None,
                }),
            ] {
                assert_generated_only(
                    &client
                        .execute(vec![Statement::Query(query)])
                        .await
                        .expect_err("typed key"),
                );
            }
        }
    });
}

#[cfg(feature = "in-memory")]
fn assert_generated_only(error: &ofdb_sql::QueryError) {
    assert_eq!(error.kind, ofdb_sql::QueryErrorKind::Rejected);
    assert!(
        error.message.contains("UUID primary keys are generated"),
        "{error}"
    );
}

#[cfg(feature = "in-memory")]
#[test]
fn generated_keys_are_returned_and_ordinary_uuids_still_work() {
    block_on(async {
        let client = Database::in_memory().client();
        let results = client.execute_sql(
            "CREATE TABLE generated (reference UUID, id UUID PRIMARY KEY); \
             INSERT INTO generated (reference) VALUES (CAST('018f0f8e-7b6d-5c4a-8f12-123456789abc' AS UUID)) RETURNING id; \
             INSERT INTO generated (reference, id) VALUES (CAST('018f0f8e-7b6d-5c4a-8f12-123456789abc' AS UUID), DEFAULT) RETURNING id",
            None,
        ).await.expect("omission and DEFAULT generate keys");
        let keys = [&results[1], &results[2]].map(|result| {
            let key = result.rows[0].values[0].as_uuid().expect("generated key");
            assert_eq!(key.get_version_num(), 7);
            assert_eq!(key.as_bytes()[8] & 0xc0, 0x80);
            result.rows[0].clone()
        });
        assert_ne!(keys[0], keys[1]);
        let rows = client.execute_sql("SELECT id FROM generated WHERE reference = CAST('018f0f8e-7b6d-5c4a-8f12-123456789abc' AS UUID)", None).await.expect("UUID predicate");
        assert_eq!(rows[0].rows.len(), 2);
        assert!(keys.iter().all(|key| rows[0].rows.contains(key)));
    });
}

#[cfg(feature = "in-memory")]
#[test]
fn default_values_inserts_one_row_with_generated_key_and_column_defaults() {
    block_on(async {
        let client = Database::in_memory().client();
        let results = client.execute_sql(
            "CREATE TABLE defaults (label TEXT DEFAULT 'configured', id UUID PRIMARY KEY); \
             INSERT INTO defaults DEFAULT VALUES RETURNING label, id; SELECT label, id FROM defaults",
            None,
        ).await.expect("insert defaults");
        let [row] = results[1].rows.as_slice() else {
            panic!("expected one inserted row")
        };
        assert_eq!(row.values[0], Value::from("configured"));
        assert_eq!(
            row.values[1]
                .as_uuid()
                .expect("generated key")
                .get_version_num(),
            7
        );
        assert_eq!(results[2].rows, results[1].rows);
    });
}

#[cfg(feature = "in-memory")]
#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "rollback consumes the transaction"
)]
fn uuid_insert_rejection_precedes_conflicts_and_preserves_atomicity() {
    block_on(async {
        let client = Database::in_memory().client();
        let results = client
            .execute_sql(
                "CREATE TABLE generated (id UUID PRIMARY KEY, label TEXT); \
             INSERT INTO generated (label) VALUES ('original') RETURNING id",
                None,
            )
            .await
            .expect("existing UUIDv7 key");
        let params = QueryParams::Positional(results[1].rows[0].values.clone());
        for sql in [
            "INSERT INTO generated VALUES ($1, 'duplicate')",
            "INSERT INTO generated VALUES ($1, 'ignored') ON CONFLICT (id) DO NOTHING",
            "INSERT INTO generated VALUES ($1, 'updated') ON CONFLICT (id) DO UPDATE SET label = EXCLUDED.label",
            "INSERT INTO generated VALUES (DEFAULT, 'partial'), ($1, 'duplicate')",
            "INSERT INTO generated VALUES (DEFAULT, 42), ($1, 'explicit') ON CONFLICT (id) DO NOTHING",
        ] {
            assert_generated_only(
                &client
                    .execute_sql(sql, Some(&params))
                    .await
                    .expect_err("supplied UUIDv7"),
            );
        }
        let rows = client
            .execute_sql("SELECT label FROM generated", None)
            .await
            .expect("read unchanged rows");
        assert_eq!(rows[0].rows, vec![Row::from(["original"])]);
        client
            .execute_sql("DELETE FROM generated WHERE id = $1", Some(&params))
            .await
            .expect("tombstone the existing row");
        let mut tx = client.transaction().await.expect("begin transaction");
        assert_generated_only(
            &tx.execute_sql(
                "INSERT INTO generated VALUES ($1, 'revived')",
                Some(&params),
            )
            .await
            .expect_err("supplied key precedes tombstone lookup"),
        );
        tx.rollback().await.expect("discard rejected transaction");
        let error = client
            .execute_sql("INSERT INTO generated VALUES (NULL, 'invalid')", None)
            .await
            .expect_err("explicit NULL is not DEFAULT");
        assert_eq!(error.kind, ofdb_sql::QueryErrorKind::Rejected);
        assert!(
            error.message.contains("Primary key must not be NULL"),
            "{error}"
        );
    });
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[test]
fn fresh_replica_retains_generated_uuid_keys_from_history() {
    use ofdb_sql::history::SyncKey;

    block_on(async {
        let writer = Database::in_memory();
        let reader = Database::in_memory();
        let results = writer
            .client()
            .execute_sql(
                "CREATE TABLE generated (id UUID PRIMARY KEY, label TEXT); \
             INSERT INTO generated (label) VALUES ('peer') RETURNING id, label",
                None,
            )
            .await
            .expect("insert on writer");
        let history = writer.export_history().await.expect("export fresh history");
        let id = *results[1].rows[0].values[0]
            .as_uuid()
            .expect("generated key");
        let user_key = SyncKey::Row {
            table: "generated".into(),
            row: id,
        };
        assert!(history.iter().any(|unit| unit.key == user_key));
        assert!(history.iter().all(|unit| {
            let SyncKey::Row { row, .. } = unit.key;
            row.get_version_num() == 7 && row.as_bytes()[8] & 0xc0 == 0x80
        }));
        reader
            .import_history(history)
            .await
            .expect("restore on fresh Replica");
        let rows = reader
            .client()
            .execute_sql("SELECT id, label FROM generated", None)
            .await
            .expect("read Replica");
        assert_eq!(rows[0].rows, results[1].rows);
    });
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one session fixture covers generated keys and later peer edits"
)]
async fn peer_session_preserves_generated_keys_and_applies_later_edits() {
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncManifest, SyncRole};
    use tokio::time::timeout;

    let a = Database::in_memory();
    let b = Database::in_memory();
    let inserted = a
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
         INSERT INTO items (label) VALUES ('original') RETURNING id",
            None,
        )
        .await
        .expect("insert locally");
    let key = &inserted[1].rows[0];
    assert_eq!(
        key.values[0]
            .as_uuid()
            .expect("generated UUID")
            .get_version_num(),
        7
    );
    let params = QueryParams::Positional(key.values.clone());
    let config = SessionConfig::default();
    for (label, receiver_config, interrupt) in [
        (
            None,
            SessionConfig {
                max_session_bytes: 1,
                ..config.clone()
            },
            false,
        ),
        (
            None,
            SessionConfig {
                max_units_per_frame: 1,
                ..config.clone()
            },
            false,
        ),
        (None, config.clone(), true),
        (Some("original"), config.clone(), false),
        (Some("updated"), config.clone(), false),
    ] {
        if label == Some("updated") {
            b.client()
                .execute_sql(
                    "UPDATE items SET label = 'updated' WHERE id = $1",
                    Some(&params),
                )
                .await
                .expect("edit on the receiving peer");
        }
        let (a_send, a_recv) = unbounded_channel();
        let (b_send, b_recv) = unbounded_channel();
        let left = Channel(a_send, b_recv);
        let right = Channel(b_send, a_recv);
        let (a_sync, b_sync) = timeout(Duration::from_secs(10), async {
            tokio::join!(
                async {
                    let mut transport = left;
                    a.history_session()
                        .exchange(&mut transport, &config, SyncRole::Initiator, || async {
                            Ok(())
                        })
                        .await
                },
                async {
                    let mut transport = right;
                    let mut batches = 0;
                    b.history_session()
                        .exchange(
                            &mut transport,
                            &receiver_config,
                            SyncRole::Responder,
                            || {
                                batches += 1;
                                let admit = !interrupt || batches == 1;
                                async move {
                                    if admit {
                                        Ok(())
                                    } else {
                                        Err("interrupted".into())
                                    }
                                }
                            },
                        )
                        .await
                },
            )
        })
        .await
        .expect("peer session completes");
        let Some(label) = label else {
            if interrupt {
                assert!(matches!(b_sync, Err(SyncError::PreApply(_))), "{b_sync:?}");
                let rows = b
                    .client()
                    .execute_sql("SELECT id, label FROM items", None)
                    .await
                    .expect("committed catalog is still visible");
                assert!(rows[0].rows.is_empty(), "denied row batch is absent");
            } else {
                assert!(
                    matches!(
                        b_sync,
                        Err(SyncError::SessionTooLarge { max: 1, .. }
                            | SyncError::MessageTooManyItems { max: 1, .. })
                    ),
                    "{b_sync:?}"
                );
                assert_eq!(
                    b.history_manifest().await.expect("unchanged destination"),
                    SyncManifest::default()
                );
            }
            assert!(a_sync.is_err(), "the peer cannot report success");
            continue;
        };
        assert!(a_sync.is_ok() && b_sync.is_ok(), "{a_sync:?}; {b_sync:?}");
        for peer in [&a, &b] {
            let rows = peer
                .client()
                .execute_sql("SELECT id, label FROM items", None)
                .await
                .expect("query synchronized row");
            assert_eq!(
                rows[0].rows,
                [Row::new(vec![key.values[0].clone(), Value::from(label)])]
            );
        }
    }
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[tokio::test]
async fn peer_session_charges_hello_and_manifest_to_one_budget() {
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{
        PROTOCOL_VERSION, PullSide, SelectionMode, SessionConfig, StateDigest, SyncError,
        SyncHello, SyncMessage, SyncRole, encode_frame,
    };

    let hello = encode_frame(&SyncMessage::Hello(SyncHello {
        protocol_version: PROTOCOL_VERSION,
        max_frame_bytes: 4096,
        selection_mode: SelectionMode::All,
        resumable: false,
        pull_side: PullSide::Exchange,
        cursor: None,
        catalog_digest: StateDigest::from_metadata(&[]),
    }))
    .expect("encode hello");
    let end = encode_frame(&SyncMessage::RangeDigestsEnd {
        page_end: None,
        has_more: false,
    })
    .expect("encode end");
    let (inject, recv) = unbounded_channel();
    let (send, _responses) = unbounded_channel();
    inject.send(hello.clone()).expect("deliver hello");
    inject.send(end.clone()).expect("deliver range digests end");
    drop(inject);
    let config = SessionConfig {
        max_session_bytes: hello.len(),
        ..SessionConfig::default()
    };
    let result = Database::in_memory()
        .history_session()
        .exchange(
            &mut Channel(send, recv),
            &config,
            SyncRole::Responder,
            || async { Ok(()) },
        )
        .await;
    assert!(
        matches!(
            result,
            Err(SyncError::SessionTooLarge { size, max })
                if size == hello.len() + end.len() && max == hello.len()
        ),
        "{result:?}"
    );
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[tokio::test]
async fn peer_session_rejects_trailing_hello_bytes() {
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncRole};

    let source = Database::in_memory();
    let target = Database::in_memory();
    let config = SessionConfig::default();
    let (send, mut capture) = unbounded_channel();
    let (inject, recv) = unbounded_channel();
    let (unused, source_recv) = unbounded_channel();
    let (target_send, _responses) = unbounded_channel();
    let mut source_wire = Channel(send, source_recv);
    let mut target_wire = Channel(target_send, recv);
    let source_exchange = source.history_session().exchange(
        &mut source_wire,
        &config,
        SyncRole::Initiator,
        || async { Ok(()) },
    );
    let receive = async {
        let mut hello = capture.recv().await.expect("capture hello");
        hello.push(0);
        inject.send(hello).expect("deliver malformed hello");
        drop(inject);
        target
            .history_session()
            .exchange(&mut target_wire, &config, SyncRole::Responder, || async {
                Ok(())
            })
            .await
    };
    let result = tokio::select! {
        result = receive => result,
        result = source_exchange => panic!("source finished early: {result:?}"),
    };
    drop(unused);
    assert!(matches!(result, Err(SyncError::Protocol(_))), "{result:?}");
}

#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "retirement must revoke the still-live transaction"
)]
async fn sql_history_fence_cancels_sync_without_retiring_the_replica() {
    use std::fs;

    use futures::poll;
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{HistoryPublication, SessionConfig, SyncError, SyncRole};
    use tokio::time::timeout;

    let directory = tempfile::tempdir().expect("Replica directory");
    let path = directory.path().join("resource.redb");
    let unrelated = directory.path().join("operator-notes");
    fs::write(&unrelated, b"keep").expect("unrelated file");
    let database = Database::open(&path).expect("open Replica");
    let issued = database.clone();
    let client = issued.client();
    client
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("commit initial history");
    let revision = issued.history_revision().await.expect("committed history");
    let publication = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        expected: revision,
        candidate: revision,
    };

    let (send, outbound) = unbounded_channel();
    let (_peer, recv) = unbounded_channel();
    let mut transport = Channel(send, recv);
    let config = SessionConfig::default();
    let mut active = Box::pin(issued.history_session().exchange(
        &mut transport,
        &config,
        SyncRole::Initiator,
        || async { Ok(()) },
    ));
    assert!(poll!(&mut active).is_pending());
    assert!(
        !outbound.is_empty(),
        "the issued handle started an exchange"
    );
    database.fence_history_sync();
    assert!(matches!(
        timeout(Duration::from_secs(5), active)
            .await
            .expect("fence releases the blocked exchange"),
        Err(SyncError::PreApply(_))
    ));
    assert!(matches!(
        issued
            .history_session()
            .publication_receipt(publication)
            .await,
        Err(SyncError::PreApply(_))
    ));
    assert!(matches!(
        issued
            .history_session()
            .resolve_publication(publication, || async { Ok(()) })
            .await,
        Err(SyncError::PreApply(_))
    ));
    assert_eq!(
        issued.history_revision().await.expect("retained history"),
        revision
    );

    let writer = client
        .transaction()
        .await
        .expect("query client remains usable");
    timeout(Duration::from_secs(5), database.retire_and_remove())
        .await
        .expect("retirement releases the idle writer")
        .expect("retire fenced Replica");
    writer
        .commit()
        .await
        .expect_err("retirement revoked the issued writer");
    assert!(!path.exists(), "retirement removes the owning Replica");
    assert!(
        database.retire_and_remove().await.is_err(),
        "the completed owner cannot retire again"
    );
    assert_eq!(
        fs::read(unrelated).expect("unrelated file survives"),
        b"keep"
    );
}

#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
#[tokio::test]
async fn native_exchange_rejects_a_detached_replica() {
    use std::{fs, os::unix::fs::symlink};

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncRole};

    let directory = tempfile::tempdir().expect("test directory");
    let root = directory.path().join("replicas");
    let moved = directory.path().join("moved");
    fs::create_dir(&root).expect("create Replica root");
    let database = Database::open(root.join("resource.redb")).expect("open Replica");
    fs::rename(&root, &moved).expect("detach Replica root");
    for state in [
        "missing",
        "symlink",
        "replaced",
        "original file in new parent",
    ] {
        match state {
            "symlink" => symlink(&moved, &root).expect("symlink to original Replica"),
            "replaced" => {
                fs::remove_file(&root).expect("remove symlink");
                fs::create_dir(&root).expect("replace Replica root");
                fs::write(root.join("resource.redb"), b"replacement")
                    .expect("replace Replica file");
            }
            "original file in new parent" => {
                fs::remove_file(root.join("resource.redb")).expect("remove replacement file");
                fs::hard_link(moved.join("resource.redb"), root.join("resource.redb"))
                    .expect("same file identity in the replacement parent");
            }
            _ => {}
        }
        let (send, sent_tx) = unbounded_channel();
        let (peer, recv) = unbounded_channel();
        drop(peer);
        let error = database
            .history_session()
            .exchange(
                &mut Channel(send, recv),
                &SessionConfig::default(),
                SyncRole::Initiator,
                || async { Ok(()) },
            )
            .await
            .expect_err("detached Replica must fail");
        assert!(matches!(error, SyncError::Staging(_)), "{state}: {error:?}");
        assert_eq!(sent_tx.len(), 0, "{state}: no protocol frames sent");
        assert_eq!(fs::read_dir(&moved).expect("original root").count(), 1);
    }
}

#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "complex integration test with multiple setup phases"
)]
async fn native_exchange_leaves_no_named_stage_and_fails_on_write_denial() {
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
    };
    use tokio::time::timeout;

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncRole, SyncTransport};

    struct Observed<'a> {
        channel: Channel,
        root: &'a Path,
        staged: bool,
    }

    impl SyncTransport for Observed<'_> {
        type Error = &'static str;

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            self.channel.send(frame).await
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.staged |= fs::read_dir(self.root).expect("Replica root").count() > 1;
            self.channel.receive().await
        }
    }

    async fn exchange<'a>(
        databases: [&Database; 2],
        roots: [&'a Path; 2],
        write_denied: bool,
    ) -> [bool; 2] {
        let (left, left_recv) = unbounded_channel();
        let (right, right_recv) = unbounded_channel();
        let config = SessionConfig::default();
        let peer = |database: &Database, channel, root: &'a Path, role| {
            let mut transport = Observed {
                channel,
                root,
                staged: false,
            };
            let database = database.clone();
            let config = &config;
            async move {
                let result = database
                    .history_session()
                    .exchange(&mut transport, config, role, || async { Ok(()) })
                    .await;
                let Observed {
                    channel, staged, ..
                } = transport;
                drop(channel);
                (result, staged)
            }
        };
        let [a, b] = roots;
        let ((left, staged_left), (right, staged_right)) =
            timeout(Duration::from_secs(10), async {
                tokio::join!(
                    peer(
                        databases[0],
                        Channel(left, right_recv),
                        a,
                        SyncRole::Initiator
                    ),
                    peer(
                        databases[1],
                        Channel(right, left_recv),
                        b,
                        SyncRole::Responder
                    ),
                )
            })
            .await
            .expect("both peers finish");
        if write_denied {
            assert!(matches!(right, Err(SyncError::Staging(_))), "{right:?}");
            assert!(left.is_err(), "the other peer cannot complete");
        } else {
            left.expect("left exchange");
            right.expect("right exchange");
        }
        [staged_left, staged_right]
    }

    let directory = tempfile::tempdir().expect("test directory");
    let roots = [
        directory.path().join("left"),
        directory.path().join("right"),
    ];
    let paths = roots.each_ref().map(PathBuf::as_path);
    let [left, right] = roots.each_ref().map(|root| {
        fs::create_dir(root).expect("create Replica root");
        Database::open(root.join("resource.redb")).expect("open Replica")
    });
    left.client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("create history");
    assert_eq!(
        exchange([&left, &right], paths, false).await,
        [false, false]
    );
    let before = right.history_manifest().await.expect("retained history");
    left.client()
        .execute_sql("INSERT INTO items DEFAULT VALUES", None)
        .await
        .expect("insert new row so stage creation is required");
    fs::set_permissions(paths[1], fs::Permissions::from_mode(0o500)).expect("deny stage creation");
    // A privileged test process can bypass Unix mode bits.
    let denied = tempfile::tempfile_in(paths[1]).is_err();
    if denied {
        assert!(!exchange([&left, &right], paths, true).await[1]);
    }
    fs::set_permissions(paths[1], fs::Permissions::from_mode(0o700)).expect("restore permissions");
    assert_eq!(
        right
            .history_manifest()
            .await
            .expect("history after write denial"),
        before
    );
    for path in paths {
        assert_eq!(fs::read_dir(path).expect("Replica root").count(), 1);
        assert!(path.join("resource.redb").is_file());
    }
    drop(right);
    let unrelated = paths[1].join("operator-notes");
    fs::write(&unrelated, b"keep").expect("unrelated local file");
    let reopened = Database::open_existing(paths[1].join("resource.redb")).expect("reopen Replica");
    assert_eq!(
        reopened
            .history_manifest()
            .await
            .expect("retained history after reopen"),
        before
    );
    assert_eq!(
        fs::read(unrelated).expect("unrelated file survives reopen"),
        b"keep"
    );
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("test directory")
            .count(),
        2
    );
}

#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
#[tokio::test]
async fn native_exchange_rejects_root_symlinked_after_protocol_starts() {
    use std::{fs, os::unix::fs::symlink};

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncManifest, SyncRole, SyncTransport};
    use tokio::time::timeout;

    struct SwapRoot<'a> {
        channel: Channel,
        root: &'a Path,
        moved: &'a Path,
        outside: &'a Path,
    }

    impl SyncTransport for SwapRoot<'_> {
        type Error = &'static str;

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            if !self.moved.exists() {
                fs::rename(self.root, self.moved).expect("move original root");
                symlink(self.outside, self.root).expect("redirect the configured root outside");
            }
            self.channel.send(frame).await
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.channel.receive().await
        }
    }

    let directory = tempfile::tempdir().expect("test directory");
    let root = directory.path().join("replicas");
    let moved = directory.path().join("detached");
    let outside = directory.path().join("outside");
    fs::create_dir(&outside).expect("create unrelated directory");
    fs::create_dir(&root).expect("create Replica root");
    let target = Database::open(root.join("resource.redb")).expect("open Replica");
    // Even a link to the original file must not make the unrelated root valid.
    fs::hard_link(root.join("resource.redb"), outside.join("resource.redb"))
        .expect("link existing Replica file");
    let source = Database::in_memory();
    source
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("outgoing history");
    let (to_target, target_rx) = unbounded_channel();
    let (to_source, source_rx) = unbounded_channel();
    let mut receiver = SwapRoot {
        channel: Channel(to_source, target_rx),
        root: &root,
        moved: &moved,
        outside: &outside,
    };
    let mut sender = Channel(to_target, source_rx);
    let config = SessionConfig::default();
    let error = timeout(Duration::from_secs(10), async {
        tokio::select! {
            result = target.history_session().exchange(&mut receiver, &config, SyncRole::Responder, || async { Ok(()) }) => result.expect_err("escaping root must fail"),
            result = source.history_session().exchange(&mut sender, &config, SyncRole::Initiator, || async { Ok(()) }) => panic!("source exited before the destination denied the swap: {result:?}"),
        }
    }).await.expect("exchange deadline");
    assert!(matches!(error, SyncError::Staging(_)), "{error:?}");
    assert!(moved.is_dir(), "swap occurred during the protocol");
    for path in [&moved, &outside] {
        assert_eq!(fs::read_dir(path).expect("list directory").count(), 1);
    }
    assert_eq!(
        target.history_manifest().await.expect("unchanged history"),
        SyncManifest::default()
    );
}

#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
async fn wait_for_owner_kill(root: &Path) -> ! {
    use std::os::unix::fs::MetadataExt;

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncRole, SyncTransport};

    struct PauseWithStagedRecords<'a>(Channel, &'a Path);

    impl SyncTransport for PauseWithStagedRecords<'_> {
        type Error = &'static str;

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            self.0.send(frame).await
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            let staged_records = fs::read_dir("/proc/self/fd")
                .expect("inspect open Linux descriptors")
                .flatten()
                .any(|entry| {
                    let path = entry.path();
                    fs::read_link(&path).is_ok_and(|link| link.parent() == Some(self.1))
                        && fs::metadata(path)
                            .is_ok_and(|meta| meta.is_file() && meta.nlink() == 0 && meta.len() > 0)
                });
            if staged_records {
                let parent = self.1.parent().expect("test directory");
                fs::write(parent.join("ready"), b"staged records").expect("signal parent");
                pending().await
            } else {
                self.0.receive().await
            }
        }
    }

    const INTERRUPTED: &str =
        "CREATE TABLE interrupted (id UUID PRIMARY KEY); INSERT INTO interrupted DEFAULT VALUES";

    let target = Database::open_existing(root.join("resource.redb")).expect("open child Replica");
    let source = Database::in_memory();
    source
        .client()
        .execute_sql(INTERRUPTED, None)
        .await
        .expect("outgoing history");
    let (to_target, target_rx) = unbounded_channel();
    let (to_source, source_rx) = unbounded_channel();
    let mut receiver = PauseWithStagedRecords(Channel(to_source, target_rx), root);
    let mut sender = Channel(to_target, source_rx);
    let config = SessionConfig::default();
    tokio::select! {
        result = target.history_session().exchange(&mut receiver, &config, SyncRole::Responder, || async { Ok(()) }) => panic!("target exited before kill: {result:?}"),
        result = source.history_session().exchange(&mut sender, &config, SyncRole::Initiator, || async { Ok(()) }) => panic!("source exited before kill: {result:?}"),
    }
}

#[cfg(all(target_os = "linux", feature = "redb", feature = "validated-history"))]
#[tokio::test]
async fn native_stage_disappears_on_sigkill_and_replica_reopens() {
    use std::{env, fs, os::unix::process::ExitStatusExt, process::Command, thread, time::Instant};

    const ROOT: &str = "OFDB_SQL_KILL_TEST_ROOT";
    const RETAINED: &str = "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); INSERT INTO items (label) VALUES ('retained')";
    if let Some(root) = env::var_os(ROOT) {
        wait_for_owner_kill(Path::new(&root)).await;
    }

    let directory = tempfile::tempdir().expect("test directory");
    let root = directory.path().join("owning-replica");
    fs::create_dir(&root).expect("create Replica directory");
    let path = root.join("resource.redb");
    let target = Database::open(&path).expect("create target");
    target
        .client()
        .execute_sql(RETAINED, None)
        .await
        .expect("retained history");
    let before = target.history_manifest().await.expect("retained manifest");
    drop(target);
    let notes = root.join("operator-notes");
    fs::write(&notes, b"keep").expect("unrelated file");
    let entries = || fs::read_dir(&root).expect("list Replica directory").count();

    let mut child = Command::new(env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "native_stage_disappears_on_sigkill_and_replica_reopens",
        ])
        .env(ROOT, &root)
        .spawn()
        .expect("start SQL owner process");
    let deadline = Instant::now() + Duration::from_secs(15);
    let ready = directory.path().join("ready");
    let staged = loop {
        if ready.is_file() {
            break true;
        }
        if child.try_wait().expect("poll child status").is_some() || Instant::now() >= deadline {
            break false;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let live_entries = staged.then(entries);
    let _ = child.kill();
    let status = child.wait().expect("reap SQL owner");
    assert!(staged, "child never staged records: {status}");
    assert_eq!(status.signal(), Some(9), "owner must exit via SIGKILL");
    assert_eq!(live_entries, Some(2), "no named stage while syncing");
    assert_eq!(entries(), 2, "no named stage left after kill");

    let reopened = Database::open_existing(path).expect("reopen after abrupt process exit");
    assert_eq!(
        reopened.history_manifest().await.expect("reopened history"),
        before
    );
    assert_eq!(
        fs::read(notes).expect("unrelated file survives reopen"),
        b"keep"
    );
    assert_eq!(entries(), 2, "reopen does not remove unrelated files");
}

#[cfg(all(
    target_os = "linux",
    feature = "in-memory",
    feature = "redb",
    feature = "validated-history"
))]
#[tokio::test]
async fn native_history_reopens_after_partial_apply_and_only_imports_missing_rows() {
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncRole};
    use tokio::time::timeout;

    let dir = tempfile::tempdir().expect("Replica directory");
    let path = dir.path().join("replica.redb");
    let source = Database::in_memory();
    source
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("commit source history");
    let mut target = Database::open(&path).expect("create destination");
    let config = SessionConfig::default();
    for (interrupt, received) in [(true, 0), (false, 1), (false, 0)] {
        let (to_target, target_rx) = unbounded_channel();
        let (to_source, source_rx) = unbounded_channel();
        let (sent, applied) = timeout(Duration::from_secs(10), async {
            tokio::join!(
                async {
                    source
                        .history_session()
                        .exchange(
                            &mut Channel(to_target, source_rx),
                            &config,
                            SyncRole::Initiator,
                            || async { Ok(()) },
                        )
                        .await
                },
                async {
                    let mut admissions = 0;
                    target
                        .history_session()
                        .exchange(
                            &mut Channel(to_source, target_rx),
                            &config,
                            SyncRole::Responder,
                            || {
                                admissions += 1;
                                let allowed = !interrupt || admissions == 1;
                                async move {
                                    if allowed {
                                        Ok(())
                                    } else {
                                        Err("stop before row apply".into())
                                    }
                                }
                            },
                        )
                        .await
                },
            )
        })
        .await
        .expect("exchange deadline");
        if interrupt {
            assert!(sent.is_err());
            assert!(
                matches!(applied, Err(SyncError::PreApply(_))),
                "{applied:?}"
            );
        } else {
            sent.expect("source completes");
            let stats = applied.expect("destination completes");
            assert_eq!(stats.received_snapshots + stats.received_changes, received);
        }
        drop(target);
        target = Database::open_existing(&path).expect("reopen destination");
        if interrupt {
            let result = target
                .client()
                .execute_sql("SELECT id FROM items", None)
                .await
                .expect("catalog remains committed");
            assert!(result[0].rows.is_empty(), "interrupted row is absent");
        } else {
            assert_eq!(
                target
                    .history_revision()
                    .await
                    .expect("destination revision"),
                source.history_revision().await.expect("source revision"),
            );
        }
    }
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
mod history_transport {
    use core::future::ready;

    use ofdb_sql::history::SyncTransport;
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

    pub use tokio::sync::mpsc::unbounded_channel;

    pub struct Channel(pub UnboundedSender<Vec<u8>>, pub UnboundedReceiver<Vec<u8>>);

    impl SyncTransport for Channel {
        type Error = &'static str;

        fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> + Send {
            ready(self.0.send(frame).map_err(|_error| "peer closed"))
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.1.recv().await.ok_or("peer closed")
        }
    }
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[tokio::test]
async fn local_metadata_storage_is_not_a_sql_table_or_index() {
    let database = Database::in_memory();
    let client = database.client();
    client
        .execute_sql("CREATE TABLE documents (id INTEGER PRIMARY KEY)", None)
        .await
        .expect("regular tables can be created");
    for sql in [
        r#"CREATE TABLE "ofdb:local:initial-restore" (id INTEGER PRIMARY KEY)"#,
        r#"CREATE INDEX "ofdb:local:initial-restore" ON documents (id)"#,
        r#"CREATE TABLE "ofdb:local:publish-receipts" (id INTEGER PRIMARY KEY)"#,
        r#"CREATE INDEX "ofdb:local:publish-receipts" ON documents (id)"#,
    ] {
        let error = client
            .execute_sql(sql, None)
            .await
            .expect_err("local metadata storage is reserved");
        assert!(error.to_string().contains("reserved"), "{error}");
    }
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[tokio::test]
async fn initial_restore_refuses_history_written_during_exchange() {
    use core::future::ready;
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncRole};

    let source = Database::in_memory();
    let target = Database::in_memory();
    source
        .client()
        .execute_sql("CREATE TABLE remote_items (id INTEGER PRIMARY KEY)", None)
        .await
        .expect("seed remote history");
    let config = SessionConfig::default();
    let (a_send, a_recv) = unbounded_channel();
    let (b_send, b_recv) = unbounded_channel();
    let mut pull = Channel(a_send, b_recv);
    let mut serve = Channel(b_send, a_recv);
    let (received, sent) = tokio::join!(
        target
            .history_session()
            .restore(&mut pull, &config, b"remote-id".to_vec(), || Ok(())),
        async {
            // The initiator has passed its empty preflight before sending Hello.
            let first = serve.1.recv().await.expect("restore started");
            target
                .client()
                .execute_sql("CREATE TABLE local_items (id INTEGER PRIMARY KEY)", None)
                .await
                .expect("local writer commits");
            target
                .client()
                .execute_sql("DROP TABLE local_items", None)
                .await
                .expect("leave only retained local history");
            let (queued, recv) = unbounded_channel();
            queued.send(first).expect("forward restore Hello");
            let forward = tokio::spawn(async move {
                while let Some(frame) = serve.1.recv().await {
                    if queued.send(frame).is_err() {
                        break;
                    }
                }
            });
            let result = source
                .history_session()
                .exchange(
                    &mut Channel(serve.0, recv),
                    &config,
                    SyncRole::Responder,
                    || ready(Ok(())),
                )
                .await;
            forward.abort();
            result
        },
    );
    sent.expect("remote exchange completed");
    assert!(matches!(received, Err(SyncError::DestinationHasHistory)));
    target
        .client()
        .execute_sql("SELECT * FROM remote_items", None)
        .await
        .unwrap_err();
}

#[cfg(all(feature = "redb", feature = "validated-history"))]
#[tokio::test]
async fn first_upload_rechecks_authorization_after_waiting_for_destination_writer() {
    use core::{
        future::ready,
        sync::atomic::{AtomicBool, Ordering},
    };

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{SessionConfig, SyncError, SyncManifest, SyncRole};
    use tokio::time::timeout;

    let directory = tempfile::tempdir().expect("first-upload directory");
    let target = Database::open(directory.path().join("target.redb")).expect("destination");
    let source = Database::in_memory();
    source
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("source history");
    let before = source.history_manifest().await.expect("source manifest");
    let client = target.client();
    let writer = client
        .transaction()
        .await
        .expect("hold destination writer without changes");
    let allowed = AtomicBool::new(true);
    let config = SessionConfig::default();
    let (source_send, target_receive) = unbounded_channel();
    let (target_send, source_receive) = unbounded_channel();
    let mut initiator = Channel(source_send, source_receive);
    let mut responder = Channel(target_send, target_receive);
    let check = || {
        ready(if allowed.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err("revoked".into())
        })
    };
    let (result, ()) = timeout(Duration::from_secs(10), async {
        tokio::join!(
            biased;
            target.history_session().receive_publication(&mut responder, &config, None, check, check),
            async {
                source.history_session().exchange(&mut initiator, &config, SyncRole::Initiator, || ready(Ok(()))).await.expect("SQL exchange with staged destination");
                // The responder runs first and the channel sends never suspend. Once SQL
                // finishes here, publish has already yielded on the held destination writer.
                allowed.store(false, Ordering::Relaxed);
                writer.rollback().await.expect("release unchanged destination writer");
            },
        )
    }).await.expect("first-upload deadline");
    assert!(
        matches!(result, Err(SyncError::PreApply(ref reason)) if reason == "revoked"),
        "{result:?}"
    );
    assert_eq!(
        target
            .history_manifest()
            .await
            .expect("destination manifest"),
        SyncManifest::default()
    );
    assert_eq!(
        source.history_manifest().await.expect("source manifest"),
        before
    );
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("destination directory")
            .count(),
        1,
        "rejected publication leaves only the Replica file"
    );
}

#[cfg(all(feature = "redb", feature = "validated-history"))]
#[allow(
    clippy::too_many_lines,
    reason = "complex integration test with multiple setup phases"
)]
#[allow(dead_code, reason = "test function conditionally compiled")]
async fn shared_first_upload_rechecks_after_host_writer_and_allows_control_reads() {
    use core::{
        future::ready,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    use futures::poll;
    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::{
        SharedHost,
        history::{
            SessionConfig, SyncError, SyncManifest, SyncMessage, SyncRole, SyncTransport,
            decode_frame,
        },
    };
    use tokio::{sync::Notify, time::timeout};

    struct UploadTransport<'a>(Channel, &'a AtomicUsize);
    impl SyncTransport for UploadTransport<'_> {
        type Error = &'static str;

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            if decode_frame(&frame) == Ok(SyncMessage::Done) {
                self.1.fetch_add(1, Ordering::Relaxed);
            }
            self.0.send(frame).await
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.0.receive().await
        }
    }

    let host = SharedHost::in_memory().expect("shared host");
    let control = Database::open_shared(&host, "control").expect("control namespace");
    let winner = Database::open_shared(&host, "winner").expect("writer namespace");
    let waiting = Database::open_shared(&host, "waiting").expect("destination namespace");
    let source = Database::in_memory();
    source
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("source history");
    let before = source.history_manifest().await.expect("source manifest");
    control
        .client()
        .execute_sql(
            "CREATE TABLE policy (id UUID PRIMARY KEY); INSERT INTO policy DEFAULT VALUES",
            None,
        )
        .await
        .expect("policy data");
    let control_read = || async {
        let policy = control
            .client()
            .execute_sql("SELECT id FROM policy", None)
            .await
            .expect("authorization reads the shared host");
        assert_eq!(policy[0].rows.len(), 1);
    };

    let checked = AtomicUsize::new(0);
    let winner_done = AtomicUsize::new(0);
    let waiting_done = AtomicUsize::new(0);
    let waiting_allowed = AtomicBool::new(true);
    let staged = Notify::new();
    let allow_publish = Notify::new();
    let winner_at_commit = Notify::new();
    let release_winner = Notify::new();
    #[allow(
        clippy::items_after_statements,
        reason = "local async helper function for test clarity"
    )]
    async fn upload<Q, U>(
        source: &Database,
        target: &Database,
        done: &AtomicUsize,
        check: Q,
    ) -> Result<(), SyncError<&'static str>>
    where
        Q: FnMut() -> U + Send + Copy,
        U: Future<Output = Result<(), String>> + Send,
    {
        let config = SessionConfig::default();
        let (source_send, target_receive) = unbounded_channel();
        let (target_send, source_receive) = unbounded_channel();
        let mut initiator = Channel(source_send, source_receive);
        let mut responder = UploadTransport(Channel(target_send, target_receive), done);
        let (exchange, publish) = tokio::join!(
            source
                .history_session()
                .exchange(&mut initiator, &config, SyncRole::Initiator, || {
                    ready(Ok(()))
                }),
            target.history_session().receive_publication(
                &mut responder,
                &config,
                None,
                check,
                check
            ),
        );
        exchange.expect("SQL exchange with private candidate");
        publish.map(|receipt| assert_eq!(receipt, None))
    }
    let mut waiting_upload = Box::pin(upload(&source, &waiting, &waiting_done, || async {
        if waiting_done.load(Ordering::Relaxed) == 1 && checked.fetch_add(1, Ordering::Relaxed) == 0
        {
            staged.notify_one();
            allow_publish.notified().await;
        }
        control_read().await;
        if waiting_allowed.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err("revoked".into())
        }
    }));
    let winner_checks = AtomicUsize::new(0);
    let mut winner_upload = Box::pin(upload(&source, &winner, &winner_done, || async {
        if winner_done.load(Ordering::Relaxed) == 1
            && winner_checks.fetch_add(1, Ordering::Relaxed) == 1
        {
            control_read().await;
            winner_at_commit.notify_one();
            release_winner.notified().await;
        }
        Ok(())
    }));

    timeout(Duration::from_secs(10), async {
        tokio::select! {
            () = staged.notified() => {},
            result = &mut waiting_upload => panic!("destination did not stage: {result:?}"),
        }
        tokio::select! {
            () = winner_at_commit.notified() => {},
            result = &mut winner_upload => panic!("winner did not reach its commit check: {result:?}"),
        }

        allow_publish.notify_one();
        let pending = poll!(&mut waiting_upload);
        assert!(pending.is_pending(), "publish bypassed the shared writer: {pending:?}");
        let client = control.client();
        let mut regular_write = Box::pin(client.execute_sql("INSERT INTO policy DEFAULT VALUES", None));
        assert!(poll!(&mut regular_write).is_pending(), "ordinary writes must also wait for the shared writer");
        waiting_allowed.store(false, Ordering::Relaxed);
        release_winner.notify_one();
        winner_upload.await.expect("competing writer commits");
        let result = waiting_upload.await;
        regular_write.await.expect("ordinary writer resumes");
        assert!(matches!(result, Err(SyncError::PreApply(ref reason)) if reason == "revoked"), "{result:?}");
    }).await.expect("shared publish and control-read deadline");

    assert_eq!(
        waiting.history_manifest().await.expect("empty destination"),
        SyncManifest::default()
    );
    assert_eq!(
        winner.history_manifest().await.expect("competing history"),
        before
    );
    assert_eq!(
        source.history_manifest().await.expect("unchanged source"),
        before
    );
}

#[cfg(all(feature = "redb", feature = "validated-history"))]
#[allow(
    clippy::too_many_lines,
    reason = "complex integration test with multiple setup phases"
)]
#[allow(dead_code, reason = "test function conditionally compiled")]
async fn publication_receipt_persists_across_reopen_without_entering_sql_history() {
    use core::future::ready;

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{HistoryPublication, SessionConfig, SyncError, SyncRole};

    let directory = tempfile::tempdir().expect("publication directory");
    let path = directory.path().join("publication.redb");
    let target = Database::open(&path).expect("remote destination");
    let source_root = tempfile::tempdir().expect("source Replica root");
    let source = Database::open(source_root.path().join("source.redb")).expect("source Replica");
    target
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY); INSERT INTO items DEFAULT VALUES",
            None,
        )
        .await
        .expect("existing history");
    source
        .import_history(target.export_history().await.expect("remote snapshot"))
        .await
        .expect("seed stage");
    source
        .client()
        .execute_sql("INSERT INTO items DEFAULT VALUES", None)
        .await
        .expect("new history");
    let publication = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        expected: target.history_revision().await.expect("previous revision"),
        candidate: source.history_revision().await.expect("candidate revision"),
    };
    let cancelled = HistoryPublication {
        operation: uuid::Uuid::now_v7(),
        ..publication
    };
    assert!(matches!(
        target
            .history_session()
            .resolve_publication(cancelled, || ready(Err("revoked".into())))
            .await,
        Err(SyncError::PreApply(_))
    ));
    let mismatched = HistoryPublication {
        candidate: [0; 32],
        ..cancelled
    };
    assert!(matches!(
        target
            .history_session()
            .publication_receipt(mismatched)
            .await,
        Ok(false)
    ));
    assert!(
        !target
            .history_session()
            .resolve_publication(cancelled, || ready(Ok(())))
            .await
            .expect("cancel publication")
    );
    assert_eq!(
        target
            .history_revision()
            .await
            .expect("history after cancellation"),
        publication.expected
    );
    drop(target);
    let target = Database::open_existing(&path).expect("reopen after cancellation");
    // A different tuple with the same UUID proves this is a durable record, not a missing receipt.
    assert!(matches!(
        target
            .history_session()
            .publication_receipt(mismatched)
            .await,
        Err(SyncError::PublicationAlreadyUsed)
    ));
    let config = SessionConfig::default();
    let (send_source, receive_target) = unbounded_channel();
    let (send_target, receive_source) = unbounded_channel();
    let mut initiator = Channel(send_source, receive_source);
    let mut responder = Channel(send_target, receive_target);
    let (sent, received) = tokio::join!(
        source
            .history_session()
            .exchange(&mut initiator, &config, SyncRole::Initiator, || ready(Ok(
                ()
            ))),
        target.history_session().receive_publication(
            &mut responder,
            &config,
            Some(publication),
            || ready(Ok(())),
            || ready(Ok(()))
        ),
    );
    sent.expect("owner exchange completed");
    assert_eq!(
        received.expect("guarded publication committed"),
        Some(publication)
    );
    for root in [source_root.path(), directory.path()] {
        assert_eq!(
            fs::read_dir(root).expect("Replica directory").count(),
            1,
            "completed exchange leaves only its Replica file"
        );
    }
    drop(target);
    let reopened = Database::open_existing(path).expect("reopen physical destination");
    assert!(
        reopened
            .history_session()
            .publication_receipt(publication)
            .await
            .expect("durable exact receipt")
    );
    assert_eq!(
        reopened.history_revision().await.expect("reopened history"),
        publication.candidate
    );
    assert_eq!(
        reopened.export_history().await.expect("remote history"),
        source.export_history().await.expect("stage history")
    );
}

#[cfg(all(feature = "in-memory", feature = "validated-history"))]
#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies version rejection, interrupted stream, ordering, duplicate, frame, and budget errors"
)]
async fn peer_session_rejects_incomplete_or_invalid_manifest_before_apply() {
    use core::future::ready;

    use history_transport::{Channel, unbounded_channel};
    use ofdb_sql::history::{
        MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PullSide, SelectionMode, SessionConfig, StateDigest,
        SyncError, SyncHello, SyncMessage, SyncRole, TableDictionaryEntry, TableRangeDigest,
        encode_frame,
    };

    let row_id = |id: u8| {
        let mut row = [id; 16];
        row[6] = 0x70;
        row[8] = 0x80;
        ofdb_sql::Uuid::from_bytes(row)
    };
    let hello = |version: u16| {
        encode_frame(&SyncMessage::Hello(SyncHello {
            protocol_version: version,
            max_frame_bytes: 4096,
            selection_mode: SelectionMode::All,
            resumable: false,
            pull_side: PullSide::Exchange,
            cursor: None,
            catalog_digest: StateDigest::from_metadata(&[]),
        }))
        .expect("encode hello")
    };
    let dict = encode_frame(&SyncMessage::TableDictionary(vec![TableDictionaryEntry {
        id: 0,
        name: String::from("items"),
    }]))
    .expect("encode dict");
    let entry = |id: u8| {
        let r = row_id(id);
        encode_frame(&SyncMessage::TableRangeDigests {
            level: 0,
            entries: vec![TableRangeDigest {
                table_id: 0,
                start: r,
                end: r,
                count: 1,
                digest: StateDigest::from_metadata(&[]),
            }],
        })
        .expect("encode range digest")
    };
    let target = Database::in_memory();
    let client = target.client();
    let before = target.history_revision().await.expect("local revision");

    for case in [
        "version",
        "interrupted",
        "ordering",
        "duplicate",
        "frame",
        "budget",
    ] {
        let (inject, recv) = unbounded_channel();
        let (send, _responses) = unbounded_channel();
        if case == "version" {
            inject.send(hello(PROTOCOL_VERSION + 1)).expect("Hello");
        } else {
            inject.send(hello(PROTOCOL_VERSION)).expect("Hello");
            inject.send(dict.clone()).expect("table dictionary");
            inject.send(entry(2)).expect("first range digest frame");
            match case {
                "ordering" => inject
                    .send(entry(1))
                    .expect("descending range digest frame"),
                "duplicate" => inject.send(entry(2)).expect("duplicate range digest frame"),
                "frame" => inject
                    .send(vec![0; MAX_MESSAGE_BYTES + 1])
                    .expect("oversized frame"),
                "budget" => {
                    inject.send(entry(3)).expect("second range digest frame");
                    inject.send(entry(4)).expect("third range digest frame");
                }
                _ => {}
            }
        }
        drop(inject);
        let config = SessionConfig {
            max_session_bytes: if case == "budget" { 200 } else { 4096 },
            ..SessionConfig::default()
        };
        let result = target
            .history_session()
            .exchange(
                &mut Channel(send, recv),
                &config,
                SyncRole::Responder,
                || ready(Ok(())),
            )
            .await;
        assert!(
            match case {
                "version" =>
                    matches!(result, Err(SyncError::IncompatibleProtocol(version)) if version == PROTOCOL_VERSION + 1),
                "interrupted" => matches!(result, Err(SyncError::Transport("peer closed"))),
                "ordering" | "duplicate" =>
                    matches!(&result, Err(SyncError::Protocol(message)) if message.contains("manifest keys")),
                "frame" => matches!(result, Err(SyncError::MessageTooLarge { .. })),
                "budget" => matches!(result, Err(SyncError::SessionTooLarge { max: 200, .. })),
                _ => false,
            },
            "{case}: {result:?}"
        );
        assert_eq!(
            target.history_revision().await.expect("local revision"),
            before
        );
    }
    client
        .execute_sql(
            "CREATE TABLE local_notes (n INTEGER PRIMARY KEY); INSERT INTO local_notes VALUES (1)",
            None,
        )
        .await
        .expect("local write after protocol errors");
    assert_eq!(
        client
            .execute_sql("SELECT n FROM local_notes", None)
            .await
            .expect("local read after protocol errors")[0]
            .rows,
        [Row::new(vec![Value::from(1i64)])]
    );
}
