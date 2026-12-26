use query::{QueryError, Statement};
use value::Value;

use crate::sql_statement::{CompiledStatement, Dialect};

pub use crate::sql_statement::{ident, unsupported};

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
        let compiled = CompiledStatement::translate(statement, Dialect::Postgres)?;
        Ok(Self {
            sql: compiled.sql,
            params: compiled.params,
        })
    }
}
