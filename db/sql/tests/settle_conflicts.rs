#![cfg(all(feature = "sql", feature = "in-memory", feature = "validated-history"))]

use ofdb_sql::{Database, Row, Value};

async fn execute(database: &Database, sql: &str) {
    database.client().execute_sql(sql, None).await.expect(sql);
}

async fn send(from: &Database, to: &Database) {
    let units = from.export_history().await.expect("export");
    to.import_history(units).await.expect("import");
}

/// Returns the values and the conflicted columns of the only row.
async fn row(database: &Database) -> (Vec<Value>, Vec<String>) {
    let client = database.client();
    let rows = client
        .execute_sql("SELECT uses, note FROM tokens", None)
        .await;
    let rows = rows.expect("select").remove(0).rows;
    let conflicts = client
        .row_conflicts("tokens", &Row::new(vec![Value::Text("t".into())]))
        .await
        .expect("conflicts");
    (rows[0].values.clone(), conflicts)
}

async fn concurrent(left: &str, right: &str) -> [Database; 2] {
    let databases = [Database::in_memory(), Database::in_memory()];
    let [a, b] = &databases;
    execute(
        a,
        "CREATE TABLE tokens (id TEXT PRIMARY KEY, uses INTEGER, note TEXT)",
    )
    .await;
    execute(a, "INSERT INTO tokens VALUES ('t', NULL, 'new')").await;
    send(a, b).await;
    execute(a, left).await;
    execute(b, right).await;
    send(a, b).await;
    send(b, a).await;
    databases
}

/// The greatest use wins. Notes have no rule.
fn greatest_use(table: &str, column: &str, values: &[Value]) -> Option<Value> {
    assert_eq!(table, "tokens");
    (column == "uses").then(|| values.iter().max().expect("values").clone())
}

#[tokio::test]
async fn two_databases_settle_one_conflict_with_the_same_change() {
    let [a, b] = concurrent(
        "UPDATE tokens SET uses = 1, note = 'a'",
        "UPDATE tokens SET uses = 2, note = 'b'",
    )
    .await;
    assert_eq!(row(&a).await.1, ["uses", "note"]);

    for database in [&a, &b] {
        assert_eq!(database.settle_conflicts(greatest_use).await, Ok(1));
    }
    let revision = a.history_revision().await.expect("revision");
    assert_eq!(b.history_revision().await, Ok(revision));
    for (from, to) in [(&a, &b), (&b, &a)] {
        send(from, to).await;
        assert_eq!(to.settle_conflicts(greatest_use).await, Ok(0));
        assert_eq!(to.history_revision().await, Ok(revision));
    }

    let (values, conflicts) = row(&a).await;
    assert_eq!(values[0], Value::Integer(2));
    assert_eq!(conflicts, ["note"], "a column without a rule stays");
    execute(&a, "UPDATE tokens SET uses = 3").await;
}

#[tokio::test]
async fn a_settled_conflict_does_not_restore_a_deleted_row() {
    let [a, b] = concurrent("UPDATE tokens SET uses = 1", "UPDATE tokens SET uses = 2").await;
    assert_eq!(a.settle_conflicts(greatest_use).await, Ok(1));
    execute(&b, "DELETE FROM tokens").await;
    send(&a, &b).await;
    send(&b, &a).await;
    for database in [&a, &b] {
        assert_eq!(database.settle_conflicts(greatest_use).await, Ok(0));
        let client = database.client();
        let rows = client.execute_sql("SELECT id FROM tokens", None).await;
        assert_eq!(rows.expect("select")[0].rows, []);
    }
}
