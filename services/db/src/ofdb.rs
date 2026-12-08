/// Initializes or validates one owner's current SQL schema without changing other owners.
///
/// # Errors
/// Returns an error when the schema is invalid or retained state is incompatible.
pub async fn initialize(
    client: &ofdb_sql::Client,
    schema_sql: &str,
) -> Result<(), ofdb_sql::QueryError> {
    let statements = schema_sql
        .split(';')
        .map(str::trim)
        .filter(|statement| !statement.is_empty())
        .collect::<Vec<_>>();
    if statements.is_empty() {
        return Err(ofdb_sql::QueryError::new(
            ofdb_sql::QueryErrorKind::Rejected,
            "current owner schema is empty",
        ));
    }

    let reference = ofdb_sql::Database::in_memory();
    apply(&reference.client(), &statements).await?;

    let table_names = reference.client().schema(&[], None).await?.table_names;
    let table_refs = table_names.iter().map(String::as_str).collect::<Vec<_>>();
    let mut expected = reference.client().schema(&table_refs, None).await?;
    let index_names = expected
        .indices
        .iter()
        .map(|index| index.name.as_str())
        .collect::<Vec<_>>();
    let mut actual = client.schema(&table_refs, Some(&index_names)).await?;
    if !actual
        .table_names
        .iter()
        .any(|name| expected.table_names.contains(name))
    {
        return apply(client, &statements).await;
    }

    expected
        .tables
        .sort_unstable_by(|left, right| left.name.cmp(&right.name));
    expected
        .indices
        .sort_unstable_by(|left, right| left.name.cmp(&right.name));
    actual
        .tables
        .sort_unstable_by(|left, right| left.name.cmp(&right.name));
    actual
        .indices
        .sort_unstable_by(|left, right| left.name.cmp(&right.name));
    if actual.tables == expected.tables && actual.indices == expected.indices {
        return Ok(());
    }
    Err(ofdb_sql::QueryError::new(
        ofdb_sql::QueryErrorKind::Rejected,
        "retained owner schema is incompatible; initialize a fresh database",
    ))
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume the transaction"
)]
async fn apply(client: &ofdb_sql::Client, statements: &[&str]) -> Result<(), ofdb_sql::QueryError> {
    let mut transaction = client.transaction().await?;
    for statement in statements {
        if let Err(error) = transaction
            .translate_and_execute(statement, &ofdb_sql::SqlTranslator)
            .await
        {
            transaction.rollback().await?;
            return Err(error);
        }
    }
    transaction.commit().await
}

#[cfg(test)]
mod tests {
    use super::initialize;
    use ofdb_sql::Database;

    const SCHEMA: &str = "CREATE TABLE records (id UUID PRIMARY KEY, value TEXT); CREATE INDEX records_value ON records (value);";

    #[tokio::test]
    async fn initializes_only_the_given_schema_and_is_idempotent() {
        let database = Database::in_memory();
        let client = database.client();

        initialize(&client, SCHEMA)
            .await
            .expect("first initialization");
        initialize(&client, SCHEMA)
            .await
            .expect("second initialization");

        client
            .execute_sql("SELECT * FROM records LIMIT 0", None)
            .await
            .expect("provided table");
        client
            .execute_sql("SELECT * FROM users LIMIT 0", None)
            .await
            .expect_err("other owner tables remain absent");
    }

    #[tokio::test]
    async fn rejects_incompatible_schema_without_repair() {
        let database = Database::in_memory();
        let client = database.client();
        client
            .execute_sql(
                "CREATE TABLE records (id UUID PRIMARY KEY, legacy TEXT)",
                None,
            )
            .await
            .expect("retain unsupported schema");

        initialize(&client, SCHEMA)
            .await
            .expect_err("reject incompatible retained schema");
        client
            .execute_sql("SELECT legacy FROM records LIMIT 0", None)
            .await
            .expect("retained layout is unchanged");
    }
}
