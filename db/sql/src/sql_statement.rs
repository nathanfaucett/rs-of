use std::fmt::Write;

use query::{
    AlterTableOperation, DataDefinition, Query, QueryAggregate, QueryColumn, QueryCountTarget,
    QueryExpr, QueryExprValue, QueryHavingCountOperator, QueryInsertValue, QueryInsertValues,
    QueryJoinKind, QuerySelect, QuerySortDirection, Statement,
};
use schema::ColumnSchema;
use value::{Value, ValueType};

use crate::{QueryError, QueryErrorKind};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Libsql,
}

pub struct CompiledStatement {
    dialect: Dialect,
    pub sql: String,
    pub params: Vec<Value>,
}

impl CompiledStatement {
    pub fn translate(statement: &Statement, dialect: Dialect) -> Result<Self, QueryError> {
        let mut output = Self {
            dialect,
            sql: String::new(),
            params: Vec::new(),
        };
        output.sql = match statement {
            Statement::Query(query) => output.query(query)?,
            Statement::DataDefinition(ddl) => output.ddl(ddl)?,
        };
        Ok(output)
    }

    fn ident(&self, name: &str) -> String {
        match self.dialect {
            Dialect::Postgres => ident(name),
            Dialect::Libsql => format!("`{}`", name.replace('`', "``")),
        }
    }

    fn unsupported(&self, operation: &str) -> QueryError {
        match self.dialect {
            Dialect::Postgres => unsupported(operation),
            Dialect::Libsql => QueryError::new(
                QueryErrorKind::Unsupported,
                format!("libSQL does not support ofdb {operation}"),
            ),
        }
    }
    fn bind(&mut self, value: &Value) -> Result<String, QueryError> {
        if matches!(value, Value::Type(_)) {
            return Err(self.unsupported("type values"));
        }
        self.params.push(value.clone());
        Ok(match self.dialect {
            Dialect::Postgres => format!("${}", self.params.len()),
            Dialect::Libsql => format!("?{}", self.params.len()),
        })
    }

    fn value(&mut self, value: &QueryExprValue) -> Result<String, QueryError> {
        match value {
            QueryExprValue::Value(value) => self.bind(value),
            QueryExprValue::Column(column) => Ok(self.column_sql(column)),
            QueryExprValue::ExcludedColumn(column) => {
                Ok(format!("excluded.{}", self.ident(column)))
            }
            QueryExprValue::ScalarSubquery(select) => Ok(format!("({})", self.select(select)?)),
        }
    }

    fn expr(&mut self, expr: &QueryExpr) -> Result<String, QueryError> {
        let (left, op, right) = match expr {
            QueryExpr::Value(value) => return self.value(value),
            QueryExpr::Not(expr) => return Ok(format!("(NOT {})", self.expr(expr)?)),
            QueryExpr::IsNull(expr) => return Ok(format!("({} IS NULL)", self.expr(expr)?)),
            QueryExpr::IsNotNull(expr) => return Ok(format!("({} IS NOT NULL)", self.expr(expr)?)),
            QueryExpr::Exists(_) => return Err(self.unsupported("EXISTS expression")),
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

    #[allow(
        clippy::too_many_lines,
        reason = "keep the SQL clause order in one renderer"
    )]
    fn select(&mut self, select: &QuerySelect) -> Result<String, QueryError> {
        let mut projection = Vec::new();
        for (index, column) in select.projection.iter().enumerate() {
            if let Some(Some(concat)) = select.text_concats.get(index) {
                let literal = self.bind(&Value::Text(concat.literal.clone()))?;
                projection.push(format!(
                    "({} || {literal}) AS {}",
                    self.column_sql(&concat.column),
                    self.ident(&concat.alias)
                ));
            } else {
                projection.push(self.column_sql(column));
            }
        }
        for aggregate in &select.aggregates {
            projection.push(match aggregate {
                QueryAggregate::Count(target) => match target {
                    QueryCountTarget::AllRows => "COUNT(*)".into(),
                    QueryCountTarget::Single(name) => format!("COUNT({})", self.ident(name)),
                    QueryCountTarget::Distinct(name) => {
                        format!("COUNT(DISTINCT {})", self.ident(name))
                    }
                    QueryCountTarget::DistinctMulti(names) => {
                        if self.dialect == Dialect::Libsql {
                            return Err(self.unsupported("multi-column COUNT DISTINCT"));
                        }
                        format!("COUNT(DISTINCT ({}))", self.names_sql(names))
                    }
                },
                QueryAggregate::Sum(c) => format!("SUM({})", self.column_sql(c)),
                QueryAggregate::Avg(c) => match self.dialect {
                    Dialect::Postgres => format!("AVG({})::DOUBLE PRECISION", self.column_sql(c)),
                    Dialect::Libsql => format!("AVG({})", self.column_sql(c)),
                },
                QueryAggregate::Min(c) => format!("MIN({})", self.column_sql(c)),
                QueryAggregate::Max(c) => format!("MAX({})", self.column_sql(c)),
            });
        }
        if projection.is_empty() {
            projection.push("*".into());
        }
        let mut sql = format!(
            "SELECT {}{} FROM {}",
            if select.distinct { "DISTINCT " } else { "" },
            projection.join(", "),
            self.ident(&select.from.table)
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
                self.ident(&join.table),
                self.expr(&join.on)?
            )
            .expect("writing to String cannot fail");
        }
        sql.push_str(&self.predicate(select.predicate.as_ref())?);
        if !select.group_by.is_empty() {
            write!(sql, " GROUP BY {}", self.columns_sql(&select.group_by))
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
                        self.column_sql(&order.by),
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
            if self.dialect == Dialect::Libsql && select.limit.is_none() {
                sql.push_str(" LIMIT -1");
            }
            write!(sql, " OFFSET {offset}").expect("writing to String cannot fail");
        }
        Ok(sql)
    }

    fn insert_values(&mut self, insert: &QueryInsertValues) -> Result<String, QueryError> {
        if insert.rows.is_empty() {
            return Err(self.unsupported("empty INSERT"));
        }
        let mut sql = format!("INSERT INTO {}", self.ident(&insert.table));
        if insert.columns.is_empty() && matches!(insert.rows.as_slice(), [row] if row.is_empty()) {
            sql.push_str(" DEFAULT VALUES");
        } else {
            if !insert.columns.is_empty() {
                write!(sql, " ({})", self.names_sql(&insert.columns))
                    .expect("writing to String cannot fail");
            }
            let mut rows = Vec::new();
            for row in &insert.rows {
                let values = row
                    .iter()
                    .map(|value| match value {
                        QueryInsertValue::Value(value) => self.bind(value),
                        QueryInsertValue::Default if self.dialect == Dialect::Postgres => {
                            Ok("DEFAULT".into())
                        }
                        QueryInsertValue::Default => {
                            Err(self.unsupported("DEFAULT in a VALUES list"))
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                rows.push(format!("({})", values.join(", ")));
            }
            write!(sql, " VALUES {}", rows.join(", ")).expect("writing to String cannot fail");
        }
        if let Some(target) = &insert.on_conflict_do_nothing {
            sql.push_str(" ON CONFLICT");
            if !target.is_empty() {
                write!(sql, " ({})", self.names_sql(target))
                    .expect("writing to String cannot fail");
            }
            sql.push_str(" DO NOTHING");
        }
        if let Some((target, assignments)) = &insert.on_conflict_do_update {
            let updates = assignments
                .iter()
                .map(|a| {
                    Ok(format!(
                        "{} = {}",
                        self.ident(&a.column.column),
                        self.value(&a.value)?
                    ))
                })
                .collect::<Result<Vec<_>, QueryError>>()?;
            write!(
                sql,
                " ON CONFLICT ({}) DO UPDATE SET {}",
                self.names_sql(target),
                updates.join(", ")
            )
            .expect("writing to String cannot fail");
        }
        self.returning_names(&mut sql, insert.returning.as_deref());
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
                    self.ident(&insert.table),
                    values.join(", ")
                );
                self.returning_names(&mut sql, insert.returning.as_deref());
                Ok(sql)
            }
            Query::InsertValues(insert) => self.insert_values(insert),
            Query::Update(update) => {
                if !update.from.joins.is_empty() {
                    return Err(self.unsupported("UPDATE joins"));
                }
                let assignments = update
                    .assignments
                    .iter()
                    .map(|a| {
                        Ok(format!(
                            "{} = {}",
                            self.ident(&a.column.column),
                            self.value(&a.value)?
                        ))
                    })
                    .collect::<Result<Vec<_>, QueryError>>()?;
                let mut sql = format!(
                    "UPDATE {} SET {}{}",
                    self.ident(&update.from.table),
                    assignments.join(", "),
                    self.predicate(update.predicate.as_ref())?
                );
                self.returning_columns(&mut sql, update.returning.as_deref());
                Ok(sql)
            }
            Query::Delete(delete) => {
                if !delete.from.joins.is_empty() {
                    return Err(self.unsupported("DELETE joins"));
                }
                let mut sql = format!(
                    "DELETE FROM {}{}",
                    self.ident(&delete.from.table),
                    self.predicate(delete.predicate.as_ref())?
                );
                self.returning_columns(&mut sql, delete.returning.as_deref());
                Ok(sql)
            }
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "keep the SQL clause order in one renderer"
    )]
    fn ddl(&self, ddl: &DataDefinition) -> Result<String, QueryError> {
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
                    return Err(self.unsupported("inline secondary indexes"));
                }
                let mut columns = Vec::new();
                let mut keys = Vec::new();
                for column in &schema.columns {
                    columns.push(self.column_definition(column)?);
                    if column.primary_key {
                        keys.push(column.name.clone());
                    }
                }
                if !keys.is_empty() {
                    columns.push(format!("PRIMARY KEY ({})", self.names_sql(&keys)));
                }
                Ok(format!(
                    "CREATE TABLE {}{} ({}){}",
                    if *if_not_exists { "IF NOT EXISTS " } else { "" },
                    self.ident(&schema.name),
                    columns.join(", "),
                    match (self.dialect, keys.is_empty()) {
                        (Dialect::Libsql, true) => " STRICT",
                        (Dialect::Libsql, false) => " STRICT, WITHOUT ROWID",
                        (Dialect::Postgres, _) => "",
                    }
                ))
            }
            DataDefinition::AlterTable {
                table_name,
                operations,
                if_exists,
            } => {
                if self.dialect == Dialect::Libsql && *if_exists {
                    return Err(self.unsupported("ALTER TABLE IF EXISTS"));
                }
                let [operation] = operations.as_slice() else {
                    return Err(self.unsupported("multiple ALTER TABLE operations"));
                };
                let operation = match operation {
                    AlterTableOperation::AddColumn(column) if !column.primary_key => {
                        format!("ADD COLUMN {}", self.column_definition(column)?)
                    }
                    AlterTableOperation::DropColumn(name) => {
                        format!("DROP COLUMN {}", self.ident(name))
                    }
                    AlterTableOperation::RenameColumn { old_name, new_name } => {
                        format!(
                            "RENAME COLUMN {} TO {}",
                            self.ident(old_name),
                            self.ident(new_name)
                        )
                    }
                    AlterTableOperation::RenameTable { new_name } => {
                        format!("RENAME TO {}", self.ident(new_name))
                    }
                    _ => return Err(self.unsupported("ALTER TABLE operation")),
                };
                Ok(format!(
                    "ALTER TABLE {}{} {operation}",
                    if *if_exists { "IF EXISTS " } else { "" },
                    self.ident(table_name)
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
                self.ident(index_name),
                self.ident(table_name),
                self.names_sql(column_names)
            )),
            DataDefinition::DropTable {
                table_name,
                if_exists,
            } => Ok(format!(
                "DROP TABLE {}{}",
                if *if_exists { "IF EXISTS " } else { "" },
                self.ident(table_name)
            )),
            DataDefinition::DropIndex {
                index_name,
                if_exists,
            } => Ok(format!(
                "DROP INDEX {}{}",
                if *if_exists { "IF EXISTS " } else { "" },
                self.ident(index_name)
            )),
            _ => Err(self.unsupported("schema operation")),
        }
    }
    fn column_sql(&self, column: &QueryColumn) -> String {
        let name = if column.column == "*" {
            "*".into()
        } else {
            self.ident(&column.column)
        };
        if column.table.is_empty() {
            name
        } else {
            format!("{}.{name}", self.ident(&column.table))
        }
    }
    fn names_sql(&self, names: &[String]) -> String {
        names
            .iter()
            .map(|name| {
                if name == "*" {
                    "*".into()
                } else {
                    self.ident(name)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
    fn columns_sql(&self, columns: &[QueryColumn]) -> String {
        columns
            .iter()
            .map(|column| self.column_sql(column))
            .collect::<Vec<_>>()
            .join(", ")
    }
    fn returning_names(&self, sql: &mut String, columns: Option<&[String]>) {
        if let Some(columns) = columns {
            write!(sql, " RETURNING {}", self.names_sql(columns))
                .expect("writing to String cannot fail");
        }
    }
    fn returning_columns(&self, sql: &mut String, columns: Option<&[QueryColumn]>) {
        if let Some(columns) = columns {
            write!(sql, " RETURNING {}", self.columns_sql(columns))
                .expect("writing to String cannot fail");
        }
    }
    fn column_definition(&self, column: &ColumnSchema) -> Result<String, QueryError> {
        let kind = match self.dialect {
            Dialect::Libsql => match column.r#type {
                ValueType::Integer => "INTEGER",
                ValueType::Float => "REAL",
                ValueType::Text => "TEXT",
                ValueType::Blob => "BLOB",
                _ => return Err(self.unsupported("column type")),
            },
            Dialect::Postgres => match column.r#type {
                ValueType::Uuid => "UUID",
                ValueType::Bool => "BOOLEAN",
                ValueType::Integer => "BIGINT",
                ValueType::Float => "DOUBLE PRECISION",
                ValueType::Text => "TEXT",
                ValueType::Blob => "BYTEA",
                ValueType::Json => "JSONB",
                _ => return Err(self.unsupported("column type")),
            },
        };
        let mut sql = format!("{} {kind}", self.ident(&column.name));
        if column.default != Value::Null {
            write!(sql, " DEFAULT {}", self.default_sql(&column.default)?)
                .expect("writing to String cannot fail");
        }
        Ok(sql)
    }

    fn default_sql(&self, value: &Value) -> Result<String, QueryError> {
        match value {
            Value::Bool(value) if self.dialect == Dialect::Postgres => {
                Ok(if *value { "TRUE" } else { "FALSE" }.into())
            }
            Value::Integer(value) => Ok(value.to_string()),
            Value::Float(value) if value.is_finite() => Ok(match self.dialect {
                Dialect::Postgres => value.to_string(),
                Dialect::Libsql => format!("{value:e}"),
            }),
            Value::Text(value) if !value.contains('\0') => {
                Ok(format!("'{}'", value.replace('\'', "''")))
            }
            _ => Err(self.unsupported("column default")),
        }
    }
}

pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
pub fn unsupported(operation: &str) -> QueryError {
    QueryError::new(
        QueryErrorKind::Unsupported,
        format!("PostgreSQL does not support ofdb {operation}"),
    )
}
