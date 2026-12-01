#[cfg(feature = "ofdb")]
use ofdb_sql::{Client, Database, QueryError, QueryErrorKind, Row, SqlTranslator, Value};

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
#[derive(Debug, Eq, PartialEq)]
struct Catalog {
    tables: Vec<Row>,
    fields: Vec<Row>,
    indices: Vec<Row>,
    index_fields: Option<Vec<Row>>,
}

#[cfg(feature = "ofdb")]
impl Catalog {
    fn table_names(&self) -> Vec<&str> {
        self.tables
            .iter()
            .filter_map(|row| row.values.first().and_then(Value::as_text))
            .collect()
    }

    fn select(&self, expected: &Self) -> Self {
        let expected_names = expected.table_names();
        let select = |row: &Row, column: usize| {
            row.values
                .get(column)
                .and_then(Value::as_text)
                .is_some_and(|name| expected_names.contains(&name))
        };
        let same_table_set = self.table_names() == expected_names;
        Self {
            tables: self
                .tables
                .iter()
                .filter(|row| select(row, 0))
                .cloned()
                .collect(),
            fields: self
                .fields
                .iter()
                .filter(|row| select(row, 0))
                .cloned()
                .collect(),
            indices: self
                .indices
                .iter()
                .filter(|row| select(row, 1))
                .cloned()
                .collect(),
            index_fields: same_table_set.then(|| self.index_fields.clone().unwrap_or_default()),
        }
    }

    fn matches_current(&self, expected: &Self) -> bool {
        self.tables == expected.tables
            && self.fields == expected.fields
            && self.indices == expected.indices
            && self
                .index_fields
                .as_ref()
                .is_none_or(|fields| expected.index_fields.as_ref() == Some(fields))
    }
}

#[cfg(feature = "ofdb")]
async fn initialize(client: &Client, schema: Option<&str>) -> Result<(), QueryError> {
    let statements = statements(schema)?;
    let actual = catalog(client).await?;
    if actual.tables.is_empty() {
        return apply(client, &statements).await;
    }

    let reference = Database::in_memory();
    apply(&reference.client(), &statements).await?;
    let expected = catalog(&reference.client()).await?;
    let selected = actual.select(&expected);
    if selected.tables.is_empty() {
        return apply(client, &statements).await;
    }
    if selected.matches_current(&expected) {
        return Ok(());
    }
    Err(QueryError::new(
        QueryErrorKind::Rejected,
        "retained service schema is incompatible; initialize a fresh database",
    ))
}

#[cfg(feature = "ofdb")]
async fn catalog(client: &Client) -> Result<Catalog, QueryError> {
    let tables = rows(client, "SELECT name FROM tables ORDER BY name").await?;
    let fields = rows(
        client,
        "SELECT table, name, type, default, position, primary_key FROM table_fields ORDER BY table, position, name",
    )
    .await?;
    let indices = rows(
        client,
        "SELECT name, table, unique FROM indices ORDER BY name, table",
    )
    .await?;
    let index_fields = rows(
        client,
        "SELECT position, column FROM index_fields ORDER BY position, column",
    )
    .await?;
    Ok(Catalog {
        tables,
        fields,
        indices,
        index_fields: Some(index_fields),
    })
}

#[cfg(feature = "ofdb")]
async fn rows(client: &Client, sql: &str) -> Result<Vec<Row>, QueryError> {
    let mut results = client.execute_sql(sql, None).await?;
    let result = results.pop().ok_or_else(|| {
        QueryError::new(
            QueryErrorKind::Protocol,
            "missing service schema catalog result",
        )
    })?;
    Ok(result.rows)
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

#[cfg(feature = "ofdb")]
fn sql_statements(sql: &str) -> impl Iterator<Item = &str> {
    sql.split(';').map(str::trim).filter(|sql| !sql.is_empty())
}
