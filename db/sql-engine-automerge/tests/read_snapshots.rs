use std::sync::Arc;

use engine::{Engine, RowCodec};
use engine_automerge::AutomergeRowCodec;
use engine_redb::RedbKernel;
use futures::{StreamExt, channel::oneshot, executor::block_on, future::join};
use redb::{ReadableDatabase, backends::InMemoryBackend};
use sql_translator::SqlTranslator;

fn redb_fixture() -> (
    Arc<redb::Database>,
    RedbKernel,
    Engine<RedbKernel, AutomergeRowCodec>,
) {
    let raw = Arc::new(
        redb::Database::builder()
            .create_with_backend(InMemoryBackend::new())
            .expect("in-memory redb"),
    );
    let kernel = RedbKernel::new(Arc::clone(&raw));
    let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
    (raw, kernel, engine)
}

#[test]
fn reads_on_fresh_redb_do_not_ensure_catalog_tables_or_advance_revision() {
    let (raw, kernel, engine) = redb_fixture();
    block_on(async {
        assert_eq!(kernel.change_revision(), 0);
        assert_eq!(
            Box::pin(engine.table_names()).await.expect("table_names"),
            Vec::<String>::new()
        );
        Box::pin(engine.observe_schema(&[], None))
            .await
            .expect("observe empty schema");
        let rows = engine
            .translate_and_execute("SELECT name FROM tables", &SqlTranslator)
            .await
            .expect("select catalog tables");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rows, [] as [value::Row; 0]);
        engine
            .read_transaction(|codec, tx| {
                Box::pin(async move {
                    assert!(
                        codec
                            .get_row(tx, "missing", &engine::Uuid::nil())
                            .await?
                            .is_none()
                    );
                    Ok(())
                })
            })
            .await
            .expect("read_transaction on fresh database");
        assert_eq!(kernel.change_revision(), 0);
        assert_eq!(
            raw.begin_read()
                .expect("raw read")
                .list_tables()
                .expect("list tables")
                .count(),
            0
        );
    });
}

#[test]
fn read_transaction_remains_isolated_while_concurrent_writer_commits() {
    let (_, _, engine) = redb_fixture();
    block_on(async {
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
                 INSERT INTO items (label) VALUES ('before')",
                &SqlTranslator,
            )
            .await
            .expect("seed");

        let (reader_ready_tx, reader_ready_rx) = oneshot::channel();
        let (writer_done_tx, writer_done_rx) = oneshot::channel();
        let reader_engine = engine.clone();
        let reader_task = async move {
            reader_engine
                .read_transaction(|codec, tx| {
                    Box::pin(async move {
                        let initial_rows =
                            Box::pin(codec.scan_rows(tx, "items", None).collect::<Vec<_>>())
                                .await
                                .into_iter()
                                .collect::<engine::EngineResult<Vec<_>>>()?;
                        assert_eq!(initial_rows.len(), 1);
                        reader_ready_tx.send(()).expect("signal reader open");
                        writer_done_rx.await.expect("wait for concurrent commit");
                        let after_commit_rows =
                            Box::pin(codec.scan_rows(tx, "items", None).collect::<Vec<_>>())
                                .await
                                .into_iter()
                                .collect::<engine::EngineResult<Vec<_>>>()?;
                        Ok((initial_rows, after_commit_rows))
                    })
                })
                .await
        };

        let writer_task = async {
            reader_ready_rx.await.expect("wait for reader snapshot");
            engine
                .translate_and_execute(
                    "INSERT INTO items (label) VALUES ('concurrent')",
                    &SqlTranslator,
                )
                .await
                .expect("concurrent insert commits while read snapshot is open");
            let selected = engine
                .translate_and_execute("SELECT label FROM items ORDER BY label", &SqlTranslator)
                .await
                .expect("concurrent select");
            assert_eq!(selected[0].rows.len(), 2);
            writer_done_tx.send(()).expect("signal writer committed");
        };

        let (read_result, ()) = join(reader_task, writer_task).await;
        let (before, after) = read_result.expect("reader snapshot succeeds");
        assert_eq!(before, after);
        assert_eq!(after.len(), 1);
    });
}
