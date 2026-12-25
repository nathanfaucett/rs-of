use std::fmt::Write;

use query::{
    AlterTableOperation, DataDefinition, Query, QueryAggregate, QueryColumn, QueryCountTarget,
    QueryExpr, QueryExprValue, QueryHavingCountOperator, QueryInsertValue, QueryInsertValues,
    QueryJoinKind, QuerySelect, QuerySortDirection, Statement,
};
use schema::ColumnSchema;
use value::{Value, ValueType};

use crate::{QueryError, QueryErrorKind};

/// A PostgreSQL statement compiled from the shared query representation.
#[derive(Debug)]
pub struct PostgresStatement {
    pub sql: String,
    pub params: Vec<Value>,
}

impl PostgresStatement {
    /// Compiles one shared statement into PostgreSQL SQL and bound values.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported statements, expressions, or column defaults.
    pub fn translate(statement: &Statement) -> Result<Self, QueryError> {
        let mut output = Self {
            sql: String::new(),
            params: Vec::new(),
        };
        output.sql = match statement {
            Statement::Query(query) => output.query(query)?,
            Statement::DataDefinition(ddl) => Self::ddl(ddl)?,
        };
        Ok(output)
    }

    fn bind(&mut self, value: &Value) -> Result<String, QueryError> {
        if matches!(value, Value::Type(_)) {
            return Err(unsupported("type values"));
        }
        self.params.push(value.clone());
        Ok(format!("${}", self.params.len()))
    }

    fn value(&mut self, value: &QueryExprValue) -> Result<String, QueryError> {
        match value {
            QueryExprValue::Value(value) => self.bind(value),
            QueryExprValue::Column(column) => Ok(column_sql(column)),
            QueryExprValue::ExcludedColumn(column) => Ok(format!("excluded.{}", ident(column))),
            QueryExprValue::ScalarSubquery(select) => Ok(format!("({})", self.select(select)?)),
        }
    }

    fn expr(&mut self, expr: &QueryExpr) -> Result<String, QueryError> {
        let (left, op, right) = match expr {
            QueryExpr::Value(value) => return self.value(value),
            QueryExpr::Not(expr) => return Ok(format!("(NOT {})", self.expr(expr)?)),
            QueryExpr::IsNull(expr) => return Ok(format!("({} IS NULL)", self.expr(expr)?)),
            QueryExpr::IsNotNull(expr) => return Ok(format!("({} IS NOT NULL)", self.expr(expr)?)),
            QueryExpr::Exists(_) => return Err(unsupported("EXISTS expression")),
            QueryExpr::InList {
                expr,
                list,
                negated,
            } => {
                let expr = self.expr(expr)?;
                if list.is_empty() {
                    return Ok(if *negated { "TRUE" } else { "FALSE" }.into());
                }
                let list = list
                    .iter()
                    .map(|value| self.expr(value))
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(format!(
                    "({expr} {}IN ({}))",
                    if *negated { "NOT " } else { "" },
                    list.join(", ")
                ));
            }
            QueryExpr::InSubquery {
                expr,
                subquery,
                negated,
            } => {
                let expr = self.expr(expr)?;
                let select = self.select(subquery)?;
                return Ok(format!(
                    "({expr} {}IN ({select}))",
                    if *negated { "NOT " } else { "" }
                ));
            }
            QueryExpr::Like { expr, pattern } => (expr, "LIKE", pattern),
            QueryExpr::Equals(a, b) => (a, "=", b),
            QueryExpr::NotEquals(a, b) => (a, "<>", b),
            QueryExpr::LessThan(a, b) => (a, "<", b),
            QueryExpr::LessThanOrEquals(a, b) => (a, "<=", b),
            QueryExpr::GreaterThan(a, b) => (a, ">", b),
            QueryExpr::GreaterThanOrEquals(a, b) => (a, ">=", b),
            QueryExpr::And(a, b) => (a, "AND", b),
            QueryExpr::Or(a, b) => (a, "OR", b),
        };
        Ok(format!("({} {op} {})", self.expr(left)?, self.expr(right)?))
    }

    fn predicate(&mut self, predicate: Option<&QueryExpr>) -> Result<String, QueryError> {
        predicate.map_or_else(
            || Ok(String::new()),
            |predicate| self.expr(predicate).map(|sql| format!(" WHERE {sql}")),
        )
    }

    fn select(&mut self, select: &QuerySelect) -> Result<String, QueryError> {
        let mut projection = Vec::new();
        for (index, column) in select.projection.iter().enumerate() {
            if let Some(Some(concat)) = select.text_concats.get(index) {
                let literal = self.bind(&Value::Text(concat.literal.clone()))?;
                projection.push(format!(
                    "({} || {literal}) AS {}",
                    column_sql(&concat.column),
                    ident(&concat.alias)
                ));
            } else {
                projection.push(column_sql(column));
            }
        }
        for aggregate in &select.aggregates {
            projection.push(match aggregate {
                QueryAggregate::Count(target) => match target {
                    QueryCountTarget::AllRows => "COUNT(*)".into(),
                    QueryCountTarget::Single(name) => format!("COUNT({})", ident(name)),
                    QueryCountTarget::Distinct(name) => format!("COUNT(DISTINCT {})", ident(name)),
                    QueryCountTarget::DistinctMulti(names) => {
                        format!("COUNT(DISTINCT ({}))", names_sql(names))
                    }
                },
                QueryAggregate::Sum(c) => format!("SUM({})", column_sql(c)),
                QueryAggregate::Avg(c) => format!("AVG({})::DOUBLE PRECISION", column_sql(c)),
                QueryAggregate::Min(c) => format!("MIN({})", column_sql(c)),
                QueryAggregate::Max(c) => format!("MAX({})", column_sql(c)),
            });
        }
        if projection.is_empty() {
            projection.push("*".into());
        }
        let mut sql = format!(
            "SELECT {}{} FROM {}",
            if select.distinct { "DISTINCT " } else { "" },
            projection.join(", "),
            ident(&select.from.table)
        );
        for join in &select.from.joins {
            let kind = match join.kind {
                QueryJoinKind::Inner => "INNER",
                QueryJoinKind::Left => "LEFT",
                QueryJoinKind::Right => "RIGHT",
                QueryJoinKind::Full => "FULL",
            };
            write!(
                sql,
                " {kind} JOIN {} ON {}",
                ident(&join.table),
                self.expr(&join.on)?
            )
            .expect("writing to String cannot fail");
        }
        sql.push_str(&self.predicate(select.predicate.as_ref())?);
        if !select.group_by.is_empty() {
            write!(sql, " GROUP BY {}", columns_sql(&select.group_by))
                .expect("writing to String cannot fail");
        }
        if let Some(having) = &select.having {
            let op = match having.operator {
                QueryHavingCountOperator::GreaterThan => ">",
                QueryHavingCountOperator::GreaterThanOrEquals => ">=",
            };
            let value = self.bind(&Value::Integer(having.value))?;
            write!(sql, " HAVING COUNT(*) {op} {value}").expect("writing to String cannot fail");
        }
        if !select.order_by.is_empty() {
            write!(
                sql,
                " ORDER BY {}",
                select
                    .order_by
                    .iter()
                    .map(|order| format!(
                        "{} {}",
                        column_sql(&order.by),
                        match order.direction {
                            QuerySortDirection::Asc => "ASC",
                            QuerySortDirection::Desc => "DESC",
                        }
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
            .expect("writing to String cannot fail");
        }
        if let Some(limit) = select.limit {
            write!(sql, " LIMIT {limit}").expect("writing to String cannot fail");
        }
        if let Some(offset) = select.offset {
            write!(sql, " OFFSET {offset}").expect("writing to String cannot fail");
        }
        Ok(sql)
    }

    fn insert_values(&mut self, insert: &QueryInsertValues) -> Result<String, QueryError> {
        if insert.rows.is_empty() {
            return Err(unsupported("empty INSERT"));
        }
        let mut sql = format!("INSERT INTO {}", ident(&insert.table));
        if insert.columns.is_empty() && matches!(insert.rows.as_slice(), [row] if row.is_empty()) {
            sql.push_str(" DEFAULT VALUES");
        } else {
            if !insert.columns.is_empty() {
                write!(sql, " ({})", names_sql(&insert.columns))
                    .expect("writing to String cannot fail");
            }
            let mut rows = Vec::new();
            for row in &insert.rows {
                let values = row
                    .iter()
                    .map(|value| match value {
                        QueryInsertValue::Value(value) => self.bind(value),
                        QueryInsertValue::Default => Ok("DEFAULT".into()),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                rows.push(format!("({})", values.join(", ")));
            }
            write!(sql, " VALUES {}", rows.join(", ")).expect("writing to String cannot fail");
        }
        if let Some(target) = &insert.on_conflict_do_nothing {
            sql.push_str(" ON CONFLICT");
            if !target.is_empty() {
                write!(sql, " ({})", names_sql(target)).expect("writing to String cannot fail");
            }
            sql.push_str(" DO NOTHING");
        }
        if let Some((target, assignments)) = &insert.on_conflict_do_update {
            let updates = assignments
                .iter()
                .map(|a| {
                    Ok(format!(
                        "{} = {}",
                        ident(&a.column.column),
                        self.value(&a.value)?
                    ))
                })
                .collect::<Result<Vec<_>, QueryError>>()?;
            write!(
                sql,
                " ON CONFLICT ({}) DO UPDATE SET {}",
                names_sql(target),
                updates.join(", ")
            )
            .expect("writing to String cannot fail");
        }
        returning_names(&mut sql, insert.returning.as_deref());
        Ok(sql)
    }

    fn query(&mut self, query: &Query) -> Result<String, QueryError> {
        match query {
            Query::Select(select) => self.select(select),
            Query::Insert(insert) => {
                let values = insert
                    .row
                    .values
                    .iter()
                    .map(|value| self.bind(value))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut sql = format!(
                    "INSERT INTO {} VALUES ({})",
                    ident(&insert.table),
                    values.join(", ")
                );
                returning_names(&mut sql, insert.returning.as_deref());
                Ok(sql)
            }
            Query::InsertValues(insert) => self.insert_values(insert),
            Query::Update(update) => {
                if !update.from.joins.is_empty() {
                    return Err(unsupported("UPDATE joins"));
                }
                let assignments = update
                    .assignments
                    .iter()
                    .map(|a| {
                        Ok(format!(
                            "{} = {}",
                            ident(&a.column.column),
                            self.value(&a.value)?
                        ))
                    })
                    .collect::<Result<Vec<_>, QueryError>>()?;
                let mut sql = format!(
                    "UPDATE {} SET {}{}",
                    ident(&update.from.table),
                    assignments.join(", "),
                    self.predicate(update.predicate.as_ref())?
                );
                returning_columns(&mut sql, update.returning.as_deref());
                Ok(sql)
            }
            Query::Delete(delete) => {
                if !delete.from.joins.is_empty() {
                    return Err(unsupported("DELETE joins"));
                }
                let mut sql = format!(
                    "DELETE FROM {}{}",
                    ident(&delete.from.table),
                    self.predicate(delete.predicate.as_ref())?
                );
                returning_columns(&mut sql, delete.returning.as_deref());
                Ok(sql)
            }
        }
    }

    fn ddl(ddl: &DataDefinition) -> Result<String, QueryError> {
        match ddl {
            DataDefinition::CreateTable {
                schema,
                if_not_exists,
            }
            | DataDefinition::CreateTableWithIndexes {
                schema,
                if_not_exists,
                ..
            } => {
                if let DataDefinition::CreateTableWithIndexes { indexes, .. } = ddl
                    && !indexes.is_empty()
                {
                    return Err(unsupported("inline secondary indexes"));
                }
                let mut columns = Vec::new();
                let mut keys = Vec::new();
                for column in &schema.columns {
                    columns.push(column_definition(column)?);
                    if column.primary_key {
                        keys.push(column.name.clone());
                    }
                }
                if !keys.is_empty() {
                    columns.push(format!("PRIMARY KEY ({})", names_sql(&keys)));
                }
                Ok(format!(
                    "CREATE TABLE {}{} ({})",
                    if *if_not_exists { "IF NOT EXISTS " } else { "" },
                    ident(&schema.name),
                    columns.join(", ")
                ))
            }
            DataDefinition::AlterTable {
                table_name,
                operations,
                if_exists,
            } => {
                let [operation] = operations.as_slice() else {
                    return Err(unsupported("multiple ALTER TABLE operations"));
                };
                let operation = match operation {
                    AlterTableOperation::AddColumn(column) if !column.primary_key => {
                        format!("ADD COLUMN {}", column_definition(column)?)
                    }
                    AlterTableOperation::DropColumn(name) => format!("DROP COLUMN {}", ident(name)),
                    AlterTableOperation::RenameColumn { old_name, new_name } => {
                        format!("RENAME COLUMN {} TO {}", ident(old_name), ident(new_name))
                    }
                    AlterTableOperation::RenameTable { new_name } => {
                        format!("RENAME TO {}", ident(new_name))
                    }
                    _ => return Err(unsupported("ALTER TABLE operation")),
                };
                Ok(format!(
                    "ALTER TABLE {}{} {operation}",
                    if *if_exists { "IF EXISTS " } else { "" },
                    ident(table_name)
                ))
            }
            DataDefinition::CreateIndexUnresolved {
                index_name,
                table_name,
                column_names,
                unique,
                if_not_exists,
            } => Ok(format!(
                "CREATE {}INDEX {}{} ON {} ({})",
                if *unique { "UNIQUE " } else { "" },
                if *if_not_exists { "IF NOT EXISTS " } else { "" },
                ident(index_name),
                ident(table_name),
                names_sql(column_names)
            )),
            DataDefinition::DropTable {
                table_name,
                if_exists,
            } => Ok(format!(
                "DROP TABLE {}{}",
                if *if_exists { "IF EXISTS " } else { "" },
                ident(table_name)
            )),
            DataDefinition::DropIndex {
                index_name,
                if_exists,
            } => Ok(format!(
                "DROP INDEX {}{}",
                if *if_exists { "IF EXISTS " } else { "" },
                ident(index_name)
            )),
            _ => Err(unsupported("schema operation")),
        }
    }
}

pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
fn column_sql(column: &QueryColumn) -> String {
    let name = if column.column == "*" {
        "*".into()
    } else {
        ident(&column.column)
    };
    if column.table.is_empty() {
        name
    } else {
        format!("{}.{name}", ident(&column.table))
    }
}
fn names_sql(names: &[String]) -> String {
    names
        .iter()
        .map(|name| if name == "*" { "*".into() } else { ident(name) })
        .collect::<Vec<_>>()
        .join(", ")
}
fn columns_sql(columns: &[QueryColumn]) -> String {
    columns
        .iter()
        .map(column_sql)
        .collect::<Vec<_>>()
        .join(", ")
}
fn returning_names(sql: &mut String, columns: Option<&[String]>) {
    if let Some(columns) = columns {
        write!(sql, " RETURNING {}", names_sql(columns)).expect("writing to String cannot fail");
    }
}
fn returning_columns(sql: &mut String, columns: Option<&[QueryColumn]>) {
    if let Some(columns) = columns {
        write!(sql, " RETURNING {}", columns_sql(columns)).expect("writing to String cannot fail");
    }
}
fn column_definition(column: &ColumnSchema) -> Result<String, QueryError> {
    let kind = match column.r#type {
        ValueType::Uuid => "UUID",
        ValueType::Bool => "BOOLEAN",
        ValueType::Integer => "BIGINT",
        ValueType::Float => "DOUBLE PRECISION",
        ValueType::Text => "TEXT",
        ValueType::Blob => "BYTEA",
        ValueType::Json => "JSONB",
        _ => return Err(unsupported("column type")),
    };
    let mut sql = format!("{} {kind}", ident(&column.name));
    if column.default != Value::Null {
        write!(sql, " DEFAULT {}", default_sql(&column.default)?)
            .expect("writing to String cannot fail");
    }
    Ok(sql)
}

fn default_sql(value: &Value) -> Result<String, QueryError> {
    match value {
        Value::Bool(value) => Ok(if *value { "TRUE" } else { "FALSE" }.into()),
        Value::Integer(value) => Ok(value.to_string()),
        Value::Float(value) if value.is_finite() => Ok(value.to_string()),
        Value::Text(value) => Ok(format!("'{}'", value.replace('\'', "''"))),
        _ => Err(unsupported("column default")),
    }
}

pub fn unsupported(operation: &str) -> QueryError {
    QueryError::new(
        QueryErrorKind::Unsupported,
        format!("PostgreSQL does not support ofdb {operation}"),
    )
}
