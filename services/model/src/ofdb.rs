#[cfg(feature = "ofdb")]
use ofdb_sql::{Client, Database, QueryError, QueryErrorKind, SqlTranslator};

pub const SCHEMA_SQL: &str = include_str!("../schema.sql");

/// Initializes or validates the complete shared schema.
///
/// # Errors
/// Returns an error if the current SQL is invalid or the retained schema is incompatible.
#[cfg(feature = "ofdb")]
pub async fn up(client: &Client) -> Result<(), QueryError> {
    initialize(client, None).await
}

/// Initializes or validates only the Device schema for a standalone owner.
///
/// # Errors
/// Returns an error if the current SQL is invalid or the retained schema is incompatible.
#[cfg(feature = "ofdb")]
pub async fn up_device(client: &Client) -> Result<(), QueryError> {
    initialize(client, Some("device")).await
}

/// Initializes or validates only the database catalog schema for a standalone Storage owner.
///
/// # Errors
/// Returns an error if the current SQL is invalid or the retained schema is incompatible.
#[cfg(feature = "ofdb")]
pub async fn up_storage_catalog(client: &Client) -> Result<(), QueryError> {
    initialize(client, Some("storage_catalog")).await
}

#[cfg(feature = "ofdb")]
async fn initialize(client: &Client, schema: Option<&str>) -> Result<(), QueryError> {
    let statements = statements(schema)?;
    let reference = Database::in_memory();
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
    Err(incompatible_schema())
}

#[cfg(feature = "ofdb")]
fn incompatible_schema() -> QueryError {
    QueryError::new(
        QueryErrorKind::Rejected,
        "retained service schema is incompatible; initialize a fresh database",
    )
}

#[cfg(feature = "ofdb")]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume the transaction"
)]
async fn apply(client: &Client, statements: &[&str]) -> Result<(), QueryError> {
    let mut transaction = client.transaction().await?;
    for statement in statements {
        if let Err(error) = transaction
            .translate_and_execute(statement, &SqlTranslator)
            .await
        {
            transaction.rollback().await?;
            return Err(error);
        }
    }
    transaction.commit().await
}

#[cfg(feature = "ofdb")]
fn statements(schema: Option<&str>) -> Result<Vec<&'static str>, QueryError> {
    let mut statements = Vec::new();
    let mut sections = SCHEMA_SQL.split("-- schema: ");
    if let Some(sql) = sections.next()
        && schema.is_none()
    {
        statements.extend(sql_statements(sql));
    }
    for section in sections {
        if let Some((name, sql)) = section.split_once('\n')
            && schema.is_none_or(|schema| schema == name.trim())
        {
            statements.extend(sql_statements(sql));
        }
    }
    if statements.is_empty() {
        return Err(QueryError::new(
            QueryErrorKind::Rejected,
            "current service schema is empty",
        ));
    }
    Ok(statements)
}

#[cfg(all(test, feature = "ofdb"))]
mod tests {
    use super::up_storage_catalog;
    use ofdb_sql::Database;

    #[test]
    fn storage_catalog_requires_both_tables() {
        futures::executor::block_on(async {
            let client = Database::in_memory().client();
            for _ in 0..2 {
                up_storage_catalog(&client)
                    .await
                    .expect("initialize current catalog");
            }
            client
                .execute_sql("DROP TABLE kv_databases", None)
                .await
                .expect("remove KV catalog");
            up_storage_catalog(&client)
                .await
                .expect_err("reject incomplete catalog without changing it");
        });
    }
}

#[cfg(feature = "ofdb")]
fn sql_statements(sql: &str) -> impl Iterator<Item = &str> {
    sql.split(';').map(str::trim).filter(|sql| !sql.is_empty())
}
