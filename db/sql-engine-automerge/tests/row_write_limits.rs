use engine::{
    Engine, EngineError, InMemoryKernel, MAX_ROW_HISTORY_BYTES, MAX_ROW_PAYLOAD_BYTES, RowCodec,
    RowReconciler, RowWriteLimits,
};
use engine_automerge::AutomergeRowCodec;
use futures::executor::block_on;
use sql_translator::SqlTranslator;
use value::{Row, Value};

fn new_engine() -> Engine<InMemoryKernel, AutomergeRowCodec> {
    Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new())
}

#[test]
fn default_row_write_limits_match_spec_constants() {
    let engine = new_engine();
    assert_eq!(MAX_ROW_PAYLOAD_BYTES, 4 * 1024 * 1024);
    assert_eq!(MAX_ROW_HISTORY_BYTES, 8 * 1024 * 1024);
    assert_eq!(
        engine.row_write_limits(),
        RowWriteLimits {
            max_row_payload_bytes: MAX_ROW_PAYLOAD_BYTES,
            max_row_history_bytes: MAX_ROW_HISTORY_BYTES,
        }
    );
    let custom = RowWriteLimits {
        max_row_payload_bytes: 1024,
        max_row_history_bytes: 2048,
    };
    engine.set_row_write_limits(custom);
    assert_eq!(engine.row_write_limits(), custom);
}

#[test]
#[allow(
    clippy::too_many_lines,
    clippy::large_futures,
    reason = "end-to-end test verifies payload and history write limits across insert, update, upsert, and resolve"
)]
fn insert_update_on_conflict_and_resolve_enforce_payload_and_history_limits() {
    block_on(async {
        let translator = SqlTranslator;
        let engine = new_engine().with_row_write_limits(RowWriteLimits {
            max_row_payload_bytes: 256,
            max_row_history_bytes: 512,
        });
        engine
            .translate_and_execute(
                "CREATE TABLE docs (id TEXT PRIMARY KEY, body TEXT NOT NULL)",
                &translator,
            )
            .await
            .expect("create docs");

        let too_large = "a".repeat(400);
        let error = engine
            .translate_and_execute(
                &format!("INSERT INTO docs (id, body) VALUES ('r1', '{too_large}')"),
                &translator,
            )
            .await
            .expect_err("oversized insert rejected");
        assert!(matches!(error, EngineError::LimitExceeded), "{error:?}");
        let rows = engine
            .translate_and_execute("SELECT id FROM docs", &translator)
            .await
            .expect("select after rejected insert");
        assert_eq!(rows[0].rows, []);

        engine
            .translate_and_execute(
                "INSERT INTO docs (id, body) VALUES ('r1', 'ok')",
                &translator,
            )
            .await
            .expect("small insert succeeds");

        let error = engine
            .translate_and_execute(
                &format!("UPDATE docs SET body = '{too_large}' WHERE id = 'r1'"),
                &translator,
            )
            .await
            .expect_err("oversized update rejected");
        assert!(matches!(error, EngineError::LimitExceeded), "{error:?}");
        let rows = engine
            .translate_and_execute("SELECT body FROM docs WHERE id = 'r1'", &translator)
            .await
            .expect("select after rejected update");
        assert_eq!(rows[0].rows[0].values[0], Value::Text("ok".into()));

        let error = engine
            .translate_and_execute(
                &format!(
                    "INSERT INTO docs (id, body) VALUES ('r1', '{too_large}') ON CONFLICT (id) DO UPDATE SET body = EXCLUDED.body"
                ),
                &translator,
            )
            .await
            .expect_err("oversized upsert rejected");
        assert!(matches!(error, EngineError::LimitExceeded), "{error:?}");

        let engine = new_engine().with_row_write_limits(RowWriteLimits {
            max_row_payload_bytes: 512,
            max_row_history_bytes: 400,
        });
        engine
            .translate_and_execute(
                "CREATE TABLE hist (id TEXT PRIMARY KEY, body TEXT NOT NULL)",
                &translator,
            )
            .await
            .expect("create hist");
        engine
            .translate_and_execute(
                "INSERT INTO hist (id, body) VALUES ('h1', 'seed')",
                &translator,
            )
            .await
            .expect("seed hist");
        let mut rejected = false;
        let mut last_ok = String::from("seed");
        for step in 0..80 {
            let value = format!("s{step:03}-{step:03}-{step:03}-x");
            match engine
                .translate_and_execute(
                    &format!("UPDATE hist SET body = '{value}' WHERE id = 'h1'"),
                    &translator,
                )
                .await
            {
                Ok(_) => last_ok = value,
                Err(EngineError::LimitExceeded) => {
                    rejected = true;
                    break;
                }
                Err(other) => panic!("unexpected error: {other:?}"),
            }
        }
        assert!(rejected, "history growth must hit LimitExceeded");
        let rows = engine
            .translate_and_execute("SELECT body FROM hist WHERE id = 'h1'", &translator)
            .await
            .expect("select after history limit");
        assert_eq!(rows[0].rows[0].values[0], Value::Text(last_ok));

        engine.set_row_write_limits(RowWriteLimits {
            max_row_payload_bytes: 512,
            max_row_history_bytes: 4096,
        });
        engine
            .translate_and_execute(
                "INSERT INTO hist (id, body) VALUES ('h2', 'seed')",
                &translator,
            )
            .await
            .expect("seed h2");
        let peer = new_engine();
        peer.translate_and_execute(
            "CREATE TABLE hist (id TEXT PRIMARY KEY, body TEXT NOT NULL)",
            &translator,
        )
        .await
        .expect("create peer hist");
        let h2_id = engine
            .read_transaction(|codec, tx| {
                Box::pin(async move {
                    use futures::StreamExt;
                    let stream = codec.row_ids(tx, "hist");
                    futures::pin_mut!(stream);
                    let mut last = None;
                    while let Some(item) = stream.next().await {
                        last = Some(item?);
                    }
                    Ok(last)
                })
            })
            .await
            .expect("read h2 id")
            .expect("h2 id present");
        let mut h2_id = h2_id;
        let all_ids = engine
            .read_transaction(|codec, tx| {
                Box::pin(async move {
                    use futures::StreamExt;
                    let stream = codec.row_ids(tx, "hist");
                    futures::pin_mut!(stream);
                    let mut out = Vec::new();
                    while let Some(item) = stream.next().await {
                        out.push(item?);
                    }
                    Ok(out)
                })
            })
            .await
            .expect("read all ids");
        for id in all_ids {
            let row = engine
                .read_transaction(|codec, tx| {
                    Box::pin(async move { codec.get_row(tx, "hist", &id).await })
                })
                .await
                .expect("read row");
            if row
                .as_ref()
                .is_some_and(|r| r.values[0] == Value::Text("h2".into()))
            {
                h2_id = id;
                break;
            }
        }
        let seed_state = engine
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "hist", h2_id, 4096).await })
            })
            .await
            .expect("export seed state")
            .expect("seed state present");
        peer.mutate_tables(&["hist".into()], move |codec, tx| {
            let seed_state = seed_state.clone();
            Box::pin(async move {
                let (old, new) = codec.merge_state(tx, "hist", h2_id, &seed_state).await?;
                let mut summary = engine::MutationSummary::default();
                summary.record_row(engine::RowMutation {
                    table: "hist".into(),
                    row: h2_id,
                    old,
                    new,
                });
                Ok(((), summary))
            })
        })
        .await
        .expect("seed peer row");
        engine
            .translate_and_execute(
                "UPDATE hist SET body = 'local-branch' WHERE id = 'h2'",
                &translator,
            )
            .await
            .expect("local update");
        peer.translate_and_execute(
            "UPDATE hist SET body = 'peer-branch' WHERE id = 'h2'",
            &translator,
        )
        .await
        .expect("peer update");
        let peer_state = peer
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "hist", h2_id, 4096).await })
            })
            .await
            .expect("export peer state")
            .expect("peer state present");
        engine
            .mutate_tables(&["hist".into()], move |codec, tx| {
                let peer_state = peer_state.clone();
                Box::pin(async move {
                    let (old, new) = codec.merge_state(tx, "hist", h2_id, &peer_state).await?;
                    let mut summary = engine::MutationSummary::default();
                    summary.record_row(engine::RowMutation {
                        table: "hist".into(),
                        row: h2_id,
                        old,
                        new,
                    });
                    Ok(((), summary))
                })
            })
            .await
            .expect("merge peer state");
        let conflicts = engine
            .row_conflicts("hist", &Row::new(vec![Value::Text("h2".into())]))
            .await
            .expect("read conflicts");
        assert!(
            !conflicts.is_empty(),
            "expected conflict before resolve_row"
        );

        let error = engine
            .resolve_row(
                "hist",
                &Row::new(vec![Value::Text("h2".into())]),
                vec![("body".into(), Value::Text("z".repeat(600)))],
            )
            .await
            .expect_err("oversized resolve_row rejected");
        assert!(matches!(error, EngineError::LimitExceeded), "{error:?}");
    });
}
