use engine::{Engine, InMemoryKernel, RowReconciler};
use engine_automerge::AutomergeRowCodec;
use futures::executor::block_on;
use sql_translator::SqlTranslator;
use value::{Value, ValueType};

const SCHEMA: &str = "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT)";

#[test]
fn a_dependent_change_is_inspected_against_the_earlier_staged_changes() {
    block_on(async {
        let translator = SqlTranslator;
        let source = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        let base = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        for engine in [&source, &base] {
            engine
                .translate_and_execute(SCHEMA, &translator)
                .await
                .expect("create items");
        }
        for sql in [
            "INSERT INTO items VALUES ('a', 'one')",
            "UPDATE items SET body = 'two'",
        ] {
            source
                .translate_and_execute(sql, &translator)
                .await
                .expect("write the chain");
        }
        let (row, payloads) = source
            .read_transaction(|codec, tx| {
                Box::pin(async move {
                    let row = codec.row_digests(tx, "items").await?[0].0;
                    let mut payloads = Vec::new();
                    for id in codec.change_inventory(tx, "items", row, usize::MAX).await? {
                        payloads.extend(
                            codec
                                .export_change(tx, "items", row, &id, usize::MAX)
                                .await?,
                        );
                    }
                    Ok((row, payloads))
                })
            })
            .await
            .expect("export the chain");
        assert!(payloads.len() > 1, "the fixture needs a dependent change");

        let columns = vec![
            (String::from("id"), ValueType::Text, Value::Null, true),
            (String::from("body"), ValueType::Text, Value::Null, false),
        ];
        let (value, _, observed) = base
            .read_transaction(|codec, tx| {
                Box::pin(async move {
                    let chain = payloads.iter().map(Vec::as_slice).collect::<Vec<_>>();
                    codec
                        .inspect_history(tx, "items", row, &chain, &[], &columns)
                        .await
                })
            })
            .await
            .expect("inspect the chain");

        assert_eq!(value.values, [Value::from("a"), Value::from("two")]);
        for body in ["one", "two"] {
            assert!(observed.contains(&(String::from("body"), Value::from(body))));
        }
    });
}
