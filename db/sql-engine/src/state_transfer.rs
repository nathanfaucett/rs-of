#[cfg(not(feature = "std"))]
use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};
#[cfg(feature = "std")]
use std::collections::{BTreeMap, BTreeSet};

use platform::{MaybeSend, MaybeSync};

use value::Row;

use crate::{
    Engine, EngineResult, Kernel, RowCodec, Uuid, WriteTransaction,
    executor::execution_stage,
    index::{rebuild_table, update_row, update_rows},
    schema::{
        active_table_names, active_user_row, catalog_table_for_storage, ensure,
        reconcile_schema_names, validate_row_id,
    },
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MutationSummary {
    changed_tables: BTreeSet<String>,
    row_mutations: BTreeMap<(String, Uuid), (Option<Row>, Option<Row>)>,
    catalog_changed: bool,
}

impl MutationSummary {
    pub fn record_table(&mut self, table: &str) {
        if catalog_table_for_storage(table).is_some() {
            self.catalog_changed = true;
        } else {
            self.changed_tables.insert(String::from(table));
        }
    }

    pub fn record_row(&mut self, mutation: RowMutation) {
        if catalog_table_for_storage(&mutation.table).is_some() {
            self.catalog_changed = true;
        } else {
            let entry = self
                .row_mutations
                .entry((mutation.table, mutation.row))
                .or_insert_with(|| (mutation.old, None));
            entry.1 = mutation.new;
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowMutation {
    pub table: String,
    pub row: Uuid,
    pub old: Option<Row>,
    pub new: Option<Row>,
}

impl<K, R> Engine<K, R>
where
    K: Kernel,
    R: RowCodec + MaybeSend + MaybeSync,
{
    /// Runs a read operation in one read-only snapshot without ensuring catalog tables.
    ///
    /// # Errors
    ///
    /// Returns an error for operation or storage failure.
    pub async fn read_transaction<F, O>(&self, operation: F) -> EngineResult<O>
    where
        F: for<'a> FnOnce(
            &'a R,
            &'a K::ReadTransaction,
        ) -> platform::BoxFuture<'a, EngineResult<O>>,
    {
        let transaction = self.kernel.read_transaction().await?;
        operation(self.reconciler.as_ref(), &transaction).await
    }

    /// Mutates one row in a transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for validation, operation, index maintenance, or transaction failure.
    pub async fn mutate_transaction<F, O>(
        &self,
        table: &str,
        row: Uuid,
        operation: F,
    ) -> EngineResult<O>
    where
        F: for<'a> FnOnce(
            &'a R,
            &'a mut K::WriteTransaction,
            Option<Row>,
        ) -> platform::BoxFuture<'a, EngineResult<(O, Option<Row>)>>,
    {
        validate_row_id(table, &row)?;
        let mut transaction = self.kernel.write_transaction().await?;
        let result: EngineResult<O> = async {
            ensure(&mut transaction, self.reconciler.as_ref()).await?;
            self.reconciler
                .ensure_table(&mut transaction, table)
                .await?;
            let old = self.reconciler.get_row(&transaction, table, &row).await?;
            let (output, new) =
                operation(self.reconciler.as_ref(), &mut transaction, old.clone()).await?;
            if catalog_table_for_storage(table).is_none()
                && active_user_row(&transaction, self.reconciler.as_ref(), table, &row).await?
            {
                update_row(
                    &mut transaction,
                    self.reconciler.as_ref(),
                    table,
                    row,
                    old.as_ref(),
                    new.as_ref(),
                    false,
                )
                .await?;
            }
            Ok(output)
        }
        .await;
        match result {
            Ok(output) => {
                transaction.commit().await?;
                Ok(output)
            }
            Err(error) => {
                transaction.rollback().await?;
                Err(error)
            }
        }
    }

    /// Mutates several tables in one transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for setup, operation, schema reconciliation, or commit failure.
    pub async fn mutate_tables<F, O>(&self, tables: &[String], operation: F) -> EngineResult<O>
    where
        F: for<'a> FnOnce(
            &'a R,
            &'a mut K::WriteTransaction,
        ) -> platform::BoxFuture<'a, EngineResult<(O, MutationSummary)>>,
    {
        self.mutate_tables_validated(tables, operation, |_| Ok(()))
            .await
    }

    /// Validate transaction-derived output synchronously before committing mutations.
    /// Rejection rolls back the transaction. Validation must not block or reenter it.
    ///
    /// # Errors
    ///
    /// Returns an error for setup, operation, validation, schema reconciliation, or commit failure.
    pub async fn mutate_tables_validated<F, O, V>(
        &self,
        tables: &[String],
        operation: F,
        validate: V,
    ) -> EngineResult<O>
    where
        F: for<'a> FnOnce(
            &'a R,
            &'a mut K::WriteTransaction,
        ) -> platform::BoxFuture<'a, EngineResult<(O, MutationSummary)>>,
        V: FnOnce(&O) -> EngineResult<()>,
    {
        self.mutate_tables_with_commit(tables, operation, validate, WriteTransaction::commit)
            .await
    }

    /// Commits through a caller-selected transaction commit method after mutation, validation,
    /// and index maintenance.
    ///
    /// # Errors
    ///
    /// Returns an error if setup, mutation, validation, commit, or rollback fails.
    pub async fn mutate_tables_with_commit<F, O, V, Q, U, E>(
        &self,
        tables: &[String],
        operation: F,
        validate: V,
        commit: Q,
    ) -> Result<O, E>
    where
        F: for<'a> FnOnce(
            &'a R,
            &'a mut K::WriteTransaction,
        ) -> platform::BoxFuture<'a, EngineResult<(O, MutationSummary)>>,
        V: FnOnce(&O) -> EngineResult<()>,
        Q: FnOnce(K::WriteTransaction) -> U,
        U: Future<Output = Result<(), E>>,
        E: From<crate::EngineError>,
    {
        let mut transaction = self.kernel.write_transaction().await?;
        let result: Result<O, E> = async {
            ensure(&mut transaction, self.reconciler.as_ref()).await?;
            for table in tables {
                self.reconciler
                    .ensure_table(&mut transaction, table)
                    .await?;
            }
            let (output, summary) = operation(self.reconciler.as_ref(), &mut transaction).await?;
            validate(&output)?;
            if summary.catalog_changed || !summary.changed_tables.is_empty() {
                reconcile_schema_names(&mut transaction, self.reconciler.as_ref()).await?;
            }
            if summary.catalog_changed || !summary.changed_tables.is_empty() {
                let active_tables =
                    active_table_names(&transaction, self.reconciler.as_ref()).await?;
                for table in active_tables {
                    if summary.catalog_changed || summary.changed_tables.contains(&table) {
                        self.reconciler
                            .ensure_table(&mut transaction, &table)
                            .await?;
                        execution_stage(|| {
                            rebuild_table(&mut transaction, self.reconciler.as_ref(), &table, false)
                        })
                        .await?;
                    }
                }
            }
            if !summary.catalog_changed && !summary.row_mutations.is_empty() {
                let mut grouped: BTreeMap<String, Vec<RowMutation>> = BTreeMap::new();
                for ((table, row), (old, new)) in summary.row_mutations {
                    if summary.changed_tables.contains(&table) {
                        continue;
                    }
                    grouped.entry(table.clone()).or_default().push(RowMutation {
                        table,
                        row,
                        old,
                        new,
                    });
                }
                for (table, mutations) in grouped {
                    if active_user_row(
                        &transaction,
                        self.reconciler.as_ref(),
                        &table,
                        &mutations[0].row,
                    )
                    .await?
                    {
                        update_rows(
                            &mut transaction,
                            self.reconciler.as_ref(),
                            &table,
                            &mutations,
                            false,
                        )
                        .await?;
                    }
                }
            }
            Ok(output)
        }
        .await;
        match result {
            Ok(output) => {
                commit(transaction).await?;
                Ok(output)
            }
            Err(error) => {
                transaction.rollback().await?;
                Err(error)
            }
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "row validation, mutations, and index maintenance share one transaction"
    )]
    /// Mutates several rows in one transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for validation, operation, index maintenance, or transaction failure.
    pub async fn mutate_rows<F, O>(&self, rows: &[(String, Uuid)], operation: F) -> EngineResult<O>
    where
        F: for<'a> FnOnce(
            &'a R,
            &'a mut K::WriteTransaction,
        ) -> platform::BoxFuture<'a, EngineResult<(O, Vec<RowMutation>)>>,
    {
        for (table, row) in rows {
            validate_row_id(table, row)?;
        }
        let mut transaction = self.kernel.write_transaction().await?;
        let result: EngineResult<O> = async {
            ensure(&mut transaction, self.reconciler.as_ref()).await?;
            for (table, _) in rows {
                self.reconciler
                    .ensure_table(&mut transaction, table)
                    .await?;
            }
            let (output, mutations) = operation(self.reconciler.as_ref(), &mut transaction).await?;
            for mutation in &mutations {
                validate_row_id(&mutation.table, &mutation.row)?;
            }
            let catalog_changed = mutations
                .iter()
                .any(|mutation| catalog_table_for_storage(&mutation.table).is_some());
            if catalog_changed {
                reconcile_schema_names(&mut transaction, self.reconciler.as_ref()).await?;
                let tables = active_table_names(&transaction, self.reconciler.as_ref()).await?;
                for table in tables {
                    self.reconciler
                        .ensure_table(&mut transaction, &table)
                        .await?;
                    rebuild_table(&mut transaction, self.reconciler.as_ref(), &table, false)
                        .await?;
                }
            } else {
                let mut grouped: BTreeMap<String, Vec<RowMutation>> = BTreeMap::new();
                for mutation in mutations {
                    grouped
                        .entry(mutation.table.clone())
                        .or_default()
                        .push(mutation);
                }
                for (table, table_mutations) in grouped {
                    if active_user_row(
                        &transaction,
                        self.reconciler.as_ref(),
                        &table,
                        &table_mutations[0].row,
                    )
                    .await?
                    {
                        update_rows(
                            &mut transaction,
                            self.reconciler.as_ref(),
                            &table,
                            &table_mutations,
                            false,
                        )
                        .await?;
                    }
                }
            }
            Ok(output)
        }
        .await;
        match result {
            Ok(output) => {
                transaction.commit().await?;
                Ok(output)
            }
            Err(error) => {
                transaction.rollback().await?;
                Err(error)
            }
        }
    }

    /// Lists active table names.
    ///
    /// # Errors
    ///
    /// Returns an error for catalog reads or storage failure.
    pub async fn table_names(&self) -> EngineResult<Vec<String>> {
        let transaction = self.kernel.read_transaction().await?;
        active_table_names(&transaction, self.reconciler.as_ref()).await
    }
}
