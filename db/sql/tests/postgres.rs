#![cfg(all(feature = "postgres", feature = "sql"))]

use std::env;

use ofdb_sql::{
    Client, PostgresStatement, QueryAggregate, QueryErrorKind, QueryParams, Row, SqlTranslator,
    Translator, Value,
};

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
async fn postgres_inserts_default_values() {
    let client = live_client().await;
    client.execute_sql("DROP TABLE IF EXISTS postgres_defaults; CREATE TABLE postgres_defaults (id INTEGER PRIMARY KEY DEFAULT 7)", None)
        .await.expect("create table with default");
    let rows = client
        .execute_sql(
            "INSERT INTO postgres_defaults DEFAULT VALUES RETURNING id",
            None,
        )
        .await
        .expect("insert and return default");
    assert_eq!(rows[0].rows, vec![Row::from([7_i64])]);
}

#[tokio::test]
async fn translates_owner_schema_and_bound_values() {
    let statements = SqlTranslator.translate("CREATE TABLE devices (id UUID PRIMARY KEY, data BLOB, created_at INTEGER); INSERT INTO devices (id, data, created_at) VALUES ('01890f4e-7c00-7000-8000-000000000001', NULL, 1700000000000)").await.expect("parse owner SQL");
    let ddl = PostgresStatement::translate(&statements[0]).expect("translate schema");
    assert_eq!(
        ddl.sql,
        "CREATE TABLE \"devices\" (\"id\" UUID, \"data\" BYTEA, \"created_at\" BIGINT, PRIMARY KEY (\"id\"))"
    );
    let insert = PostgresStatement::translate(&statements[1]).expect("translate insert");
    assert_eq!(
        insert.sql,
        "INSERT INTO \"devices\" (\"id\", \"data\", \"created_at\") VALUES ($1, $2, $3)"
    );
    assert_eq!(insert.params[2], Value::Integer(1_700_000_000_000));
}

#[tokio::test]
async fn translates_max_and_scalar_subqueries() {
    let statements = SqlTranslator
        .translate(
            "SELECT category, MAX(score) FROM metrics GROUP BY category; \
             SELECT id FROM metrics WHERE score = \
                (SELECT MAX(score) FROM metrics WHERE category = 'a')",
        )
        .await
        .expect("parse aggregate queries");
    let grouped = PostgresStatement::translate(&statements[0]).expect("compile grouped MAX");
    assert_eq!(
        grouped.sql,
        "SELECT \"category\", MAX(\"score\") FROM \"metrics\" GROUP BY \"category\""
    );
    let scalar = PostgresStatement::translate(&statements[1]).expect("compile scalar MAX");
    assert_eq!(
        scalar.sql,
        "SELECT \"id\" FROM \"metrics\" WHERE (\"score\" = (SELECT MAX(\"score\") FROM \"metrics\" WHERE (\"category\" = $1)))"
    );
    assert_eq!(scalar.params, vec![Value::from("a")]);
}

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
#[allow(
    clippy::too_many_lines,
    reason = "single end-to-end PostgreSQL transaction lifecycle fixture"
)]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the transaction"
)]
async fn postgres_values_and_failed_transactions() {
    let url = env::var("OF_TEST_POSTGRES_URL").expect("set disposable PostgreSQL URL");
    let client = Client::connect_postgres(&url)
        .await
        .expect("connect PostgreSQL");
    let schema = "CREATE TABLE postgres_adapter_values (id UUID PRIMARY KEY, flag BOOLEAN, number INTEGER, fraction FLOAT, bytes BLOB, data JSON, optional TEXT)";
    let id = ofdb_sql::Uuid::parse_str("01890f4e-7c00-7000-8000-000000000001").expect("test UUID");
    let expected = vec![
        Value::Uuid(id),
        Value::Bool(true),
        Value::Integer(i64::MAX),
        Value::Float(1.25),
        Value::Blob(vec![0, 255]),
        Value::Json(serde_json::json!({"owner": "O'Brien", "count": 2}).into()),
        Value::Null,
    ];
    let params = QueryParams::Positional(expected.clone());
    let mut transaction = client.transaction().await.expect("begin value transaction");
    transaction
        .execute_sql(schema, None)
        .await
        .expect("create typed table");
    let result = transaction
        .execute_sql(
            "INSERT INTO postgres_adapter_values VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING *",
            Some(&params),
        )
        .await
        .expect("bind and return all supported value types");
    assert_eq!(result[0].rows, vec![Row::new(expected)]);
    let sum = transaction
        .execute(vec![ofdb_sql::Statement::Query(ofdb_sql::Query::Select(
            ofdb_sql::QuerySelect {
                from: ofdb_sql::QueryFrom {
                    table: "postgres_adapter_values".into(),
                    joins: Vec::new(),
                },
                aggregates: vec![QueryAggregate::Sum(ofdb_sql::QueryColumn {
                    table: String::new(),
                    column: "fraction".into(),
                })],
                ..Default::default()
            },
        ))])
        .await
        .expect("sum floating-point values through the query interface");
    assert_eq!(sum[0].rows, vec![Row::new(vec![Value::Float(1.25)])]);
    let error = transaction
        .execute_sql(
            "INSERT INTO postgres_adapter_values VALUES ($1, $2, $3, $4, $5, $6, $7)",
            Some(&params),
        )
        .await
        .expect_err("duplicate key aborts transaction");
    assert_eq!(error.kind, QueryErrorKind::Rejected);
    assert_eq!(
        transaction
            .commit()
            .await
            .expect_err("failed transaction cannot commit")
            .kind,
        QueryErrorKind::Rejected
    );
    assert!(
        client
            .execute_sql("SELECT * FROM postgres_adapter_values", None)
            .await
            .is_err(),
        "DDL and writes must roll back together"
    );

    let mut transaction = client
        .transaction()
        .await
        .expect("begin translation failure");
    transaction
        .execute_sql(schema, None)
        .await
        .expect("create table before translation failure");
    transaction
        .execute_sql("not SQL", None)
        .await
        .expect_err("translation failure aborts the transaction");
    assert!(
        transaction.commit().await.is_err(),
        "translation failure cannot commit prior writes"
    );
    client
        .execute_sql("SELECT * FROM postgres_adapter_values", None)
        .await
        .expect_err("failed transaction rolls back schema");

    let mut transaction = client
        .transaction()
        .await
        .expect("begin dropped transaction");
    transaction
        .execute_sql(schema, None)
        .await
        .expect("create uncommitted table");
    drop(transaction);
    assert!(
        client
            .execute_sql("SELECT * FROM postgres_adapter_values", None)
            .await
            .is_err(),
        "drop must roll back"
    );
}

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume the transaction"
)]
async fn postgres_migrations_are_explicit_and_transactional() {
    use ofdb_sql::{Migration, MigrationPhase};

    let url = env::var("OF_TEST_POSTGRES_URL").expect("set disposable PostgreSQL URL");
    let client = Client::connect_postgres(&url)
        .await
        .expect("connect PostgreSQL");
    client.execute_sql("DROP TABLE IF EXISTS postgres_migration_entries; DROP TABLE IF EXISTS _ofdb_migrations", None).await.expect("reset disposable migration fixture");
    let client = Client::connect_postgres(&url)
        .await
        .expect("reopen PostgreSQL");
    let schema = client.schema(&[], None).await.expect("read catalog");
    assert!(
        !schema
            .table_names
            .iter()
            .any(|table| table == "_ofdb_migrations")
    );

    let migrations = [
        Migration::new(
            1,
            "create entries",
            "CREATE TABLE postgres_migration_entries (id INTEGER PRIMARY KEY, obsolete INTEGER)",
        ),
        Migration::new(
            2,
            "add label",
            "ALTER TABLE postgres_migration_entries ADD COLUMN label TEXT DEFAULT 'O''Brien'; CREATE INDEX postgres_migration_label ON postgres_migration_entries (label)",
        ),
    ];
    let mut transaction = client.transaction().await.expect("begin");
    transaction
        .migrate(&migrations)
        .await
        .expect("migrate in transaction");
    transaction.rollback().await.expect("discard migrations");
    let failed = [
        migrations[0].clone(),
        Migration::new(
            2,
            "fail after DDL",
            "ALTER TABLE postgres_migration_entries ADD COLUMN discarded INTEGER; INSERT INTO postgres_migration_entries (id, discarded) VALUES (1, 0), (1, 0)",
        ),
    ];
    let error = client
        .migrate(&failed)
        .await
        .expect_err("duplicate key rolls back version two");
    assert_eq!(error.phase, MigrationPhase::Execute);
    assert_eq!(error.source.kind, QueryErrorKind::Rejected);
    assert_eq!(
        client
            .migrate(&migrations)
            .await
            .expect("apply corrected migration")
            .applied_versions,
        vec![2]
    );
    assert_eq!(
        client
            .migrate(&migrations)
            .await
            .expect("check history on rerun")
            .applied_versions,
        [] as [u32; 0],
    );

    client
        .execute(vec![ofdb_sql::Statement::DataDefinition(
            ofdb_sql::DataDefinition::AlterTable {
                table_name: "postgres_migration_entries".into(),
                operations: vec![ofdb_sql::AlterTableOperation::DropColumn("obsolete".into())],
                if_exists: false,
            },
        )])
        .await
        .expect("drop the obsolete column with typed DDL");
    let schema = client
        .schema(&["postgres_migration_entries"], None)
        .await
        .expect("read migrated schema");
    let columns = &schema.tables[0].columns;
    assert_eq!(columns.len(), 2);
    assert_eq!(columns[1].default, Value::from("O'Brien"));
    let label_index = schema
        .indices
        .iter()
        .find(|index| index.name == "postgres_migration_label")
        .expect("read label index");
    assert_eq!(label_index.column_indices, [1]);
    let changed = [
        migrations[0].clone(),
        Migration::new(2, "add label", "DROP TABLE postgres_migration_entries"),
    ];
    let error = client
        .migrate(&changed)
        .await
        .expect_err("reject changed history");
    assert_eq!(error.phase, MigrationPhase::History);
    assert_eq!(error.source.kind, QueryErrorKind::Validation);
}

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the transaction"
)]
async fn postgres_serializable_snapshot_rejects_stale_writes() {
    let client = live_client().await;
    client.execute_sql("DROP TABLE IF EXISTS postgres_snapshot; CREATE TABLE postgres_snapshot (id INTEGER PRIMARY KEY, score INTEGER); INSERT INTO postgres_snapshot VALUES (1, 10)", None).await.expect("create snapshot fixture");
    let mut snapshot = client.transaction().await.expect("begin snapshot");
    let read = "SELECT score FROM postgres_snapshot WHERE id = 1";
    assert_eq!(
        snapshot
            .execute_sql(read, None)
            .await
            .expect("read snapshot")[0]
            .rows[0]
            .values,
        vec![Value::Integer(10)]
    );

    client
        .execute_sql("UPDATE postgres_snapshot SET score = 20 WHERE id = 1", None)
        .await
        .expect("commit concurrent writer");
    assert_eq!(
        snapshot
            .execute_sql(read, None)
            .await
            .expect("reread snapshot")[0]
            .rows[0]
            .values,
        vec![Value::Integer(10)]
    );
    let error = snapshot
        .execute_sql("UPDATE postgres_snapshot SET score = 30 WHERE id = 1", None)
        .await
        .expect_err("reject stale write");
    assert_eq!(error.kind, QueryErrorKind::Rejected);
    assert!(!error.commit_outcome_unknown());
    assert_eq!(
        snapshot
            .commit()
            .await
            .expect_err("reject failed transaction")
            .kind,
        QueryErrorKind::Rejected
    );
    assert_eq!(
        client
            .execute_sql(read, None)
            .await
            .expect("read committed state")[0]
            .rows[0]
            .values,
        vec![Value::Integer(20)]
    );
}

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
async fn postgres_rejects_unsupported_result_types_even_without_rows() {
    let client = live_client().await;
    client.execute_sql("DROP TABLE IF EXISTS postgres_unsupported; CREATE TABLE postgres_unsupported (id INTEGER PRIMARY KEY)", None).await.expect("create type fixture");
    let error = client
        .execute(vec![ofdb_sql::Statement::Query(ofdb_sql::Query::Select(
            ofdb_sql::QuerySelect {
                from: ofdb_sql::QueryFrom {
                    table: "postgres_unsupported".into(),
                    joins: Vec::new(),
                },
                aggregates: vec![QueryAggregate::Sum(ofdb_sql::QueryColumn {
                    table: String::new(),
                    column: "id".into(),
                })],
                limit: Some(0),
                ..Default::default()
            },
        ))])
        .await
        .expect_err("NUMERIC is unsupported even with zero rows");
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
}

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume their transactions"
)]
async fn postgres_execution_deadline_prevents_later_commit() {
    use std::time::Duration;

    let client = live_client().await;
    client.execute_sql("DROP TABLE IF EXISTS postgres_deadline; CREATE TABLE postgres_deadline (id INTEGER PRIMARY KEY, score INTEGER); INSERT INTO postgres_deadline VALUES (1, 10)", None).await.expect("create deadline fixture");
    let mut lock = client
        .transaction()
        .await
        .expect("begin locking transaction");
    let update = "UPDATE postgres_deadline SET score = 20 WHERE id = 1";
    lock.execute_sql(update, None).await.expect("hold row lock");

    let timed = client.clone().with_deadline(Duration::from_millis(250));
    let mut blocked = timed.transaction().await.expect("begin timed transaction");
    let error = blocked
        .execute_sql(update, None)
        .await
        .expect_err("deadline expires while waiting for row lock");
    assert_eq!(error.kind, QueryErrorKind::Timeout);
    assert!(!error.commit_outcome_unknown());
    let error = timed
        .execute_sql(update, None)
        .await
        .expect_err("batch deadline expires before commit");
    assert_eq!(error.kind, QueryErrorKind::Timeout);
    assert!(!error.commit_outcome_unknown());
    lock.rollback().await.expect("release row lock");
    assert_eq!(
        blocked
            .commit()
            .await
            .expect_err("reject timed-out transaction")
            .kind,
        QueryErrorKind::Rejected
    );
    let rows = client
        .execute_sql("SELECT score FROM postgres_deadline", None)
        .await
        .expect("read committed state");
    assert_eq!(rows[0].rows[0].values, vec![Value::Integer(10)]);
}

async fn live_client() -> Client {
    let url = env::var("OF_TEST_POSTGRES_URL").expect("set disposable PostgreSQL URL");
    Client::connect_postgres(&url)
        .await
        .expect("connect PostgreSQL")
}

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the transactions"
)]
async fn postgres_serialization_failure_at_commit_rejects_transaction() {
    let client = live_client().await;
    client.execute_sql("DROP TABLE IF EXISTS postgres_write_skew; CREATE TABLE postgres_write_skew (id INTEGER PRIMARY KEY, score INTEGER); INSERT INTO postgres_write_skew VALUES (1, 10), (2, 10)", None).await.expect("create write skew fixture");
    let mut first = client.transaction().await.expect("begin first writer");
    let mut second = client.transaction().await.expect("begin second writer");
    let read = "SELECT id, score FROM postgres_write_skew ORDER BY id";
    first
        .execute_sql(read, None)
        .await
        .expect("first reads both rows");
    second
        .execute_sql(read, None)
        .await
        .expect("second reads both rows");
    first
        .execute_sql(
            "UPDATE postgres_write_skew SET score = 0 WHERE id = 1",
            None,
        )
        .await
        .expect("first updates first row");
    second
        .execute_sql(
            "UPDATE postgres_write_skew SET score = 0 WHERE id = 2",
            None,
        )
        .await
        .expect("second updates second row");
    first.commit().await.expect("commit first writer");
    let error = second
        .commit()
        .await
        .expect_err("reject serialization conflict at commit");
    assert_eq!(error.kind, QueryErrorKind::Rejected);
    let rows = client
        .execute_sql(read, None)
        .await
        .expect("read committed state");
    assert_eq!(
        rows[0].rows[0].values,
        vec![Value::Integer(1), Value::Integer(0)]
    );
    assert_eq!(
        rows[0].rows[1].values,
        vec![Value::Integer(2), Value::Integer(10)]
    );
}

#[cfg(unix)]
mod lost_response {
    use std::{future::pending, path::Path, time::Duration};

    use tokio::{
        io::{self, AsyncReadExt, AsyncWriteExt},
        net::{UnixListener, UnixStream},
    };
    use tokio_postgres::{Config, config::Host};

    use super::{Client, QueryErrorKind, Value, env, live_client};

    #[tokio::test]
    #[ignore = "requires OF_TEST_POSTGRES_URL with one private Unix socket"]
    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction"
    )]
    async fn postgres_lost_commit_response_is_unknown() {
        let client = live_client().await;
        client.execute_sql("DROP TABLE IF EXISTS postgres_lost_commit; CREATE TABLE postgres_lost_commit (id INTEGER PRIMARY KEY)", None).await.expect("create commit fixture");

        let config: Config = env::var("OF_TEST_POSTGRES_URL")
            .expect("set disposable PostgreSQL URL")
            .parse()
            .expect("parse fixture URL");
        let [Host::Unix(directory)] = config.get_hosts() else {
            panic!("lost response fixture requires one PostgreSQL Unix socket");
        };
        let port = config.get_ports().first().copied().unwrap_or(5432);
        let socket_name = format!(".s.PGSQL.{port}");
        let server = directory.join(&socket_name);
        let proxy_dir = tempfile::tempdir().expect("create proxy directory");
        let listener =
            UnixListener::bind(proxy_dir.path().join(socket_name)).expect("bind private proxy");
        let proxy_url = format!(
            "host='{}' port={port} dbname='{}' user='{}' sslmode=disable",
            proxy_dir.path().display(),
            config.get_dbname().expect("fixture database name"),
            config.get_user().expect("fixture user name"),
        );

        let proxy = tokio::spawn(async move {
            // Connection probe rolls back. The next two connections issue COMMIT.
            for hold in [false, false, true] {
                let (downstream, _) = listener.accept().await.expect("accept proxy connection");
                tokio::spawn(relay(downstream, server.clone(), hold));
            }
        });
        let through_proxy = Client::connect_postgres(&proxy_url)
            .await
            .expect("connect through proxy");
        let mut transaction = through_proxy
            .transaction()
            .await
            .expect("begin explicit transaction");
        transaction
            .execute_sql("INSERT INTO postgres_lost_commit VALUES (1)", None)
            .await
            .expect("stage explicit insert");
        let error = transaction
            .commit()
            .await
            .expect_err("proxy drops commit response");
        assert_eq!(error.kind, QueryErrorKind::Transport);
        assert!(error.commit_outcome_unknown());

        let error = through_proxy
            .with_deadline(Duration::from_secs(1))
            .execute_sql("INSERT INTO postgres_lost_commit VALUES (2)", None)
            .await
            .expect_err("proxy withholds commit response past deadline");
        assert_eq!(error.kind, QueryErrorKind::Timeout);
        assert!(error.commit_outcome_unknown());
        proxy.await.expect("proxy accepted all test connections");

        let rows = client
            .execute_sql("SELECT id FROM postgres_lost_commit ORDER BY id", None)
            .await
            .expect("check durable state through facade");
        assert_eq!(
            rows[0]
                .rows
                .iter()
                .map(|row| row.values[0].clone())
                .collect::<Vec<_>>(),
            vec![Value::Integer(1), Value::Integer(2)]
        );
    }

    async fn relay(downstream: UnixStream, socket: impl AsRef<Path>, hold: bool) -> io::Result<()> {
        let upstream = UnixStream::connect(socket).await?;
        let (mut request, mut response) = downstream.into_split();
        let (mut replies, mut commands) = upstream.into_split();
        let forward_replies = async {
            loop {
                let tag = replies.read_u8().await?;
                let length = replies.read_u32().await?;
                let mut payload = vec![0; (length - 4) as usize];
                replies.read_exact(&mut payload).await?;
                if tag == b'C' && payload == b"COMMIT\0" {
                    // PostgreSQL completed COMMIT before the client lost its response.
                    if hold {
                        pending::<()>().await;
                    }
                    return Ok(());
                }
                response.write_u8(tag).await?;
                response.write_u32(length).await?;
                response.write_all(&payload).await?;
            }
        };
        tokio::select! {
            sent = io::copy(&mut request, &mut commands) => sent.map(|_| ()),
            received = forward_replies => received,
        }
    }
}
