use engine::{EngineError, RowReconciler};
use history::{SyncKey, SyncStateUnit, apply_sync_state_batch_for};
use value::Value;

use super::staged_history::with_engine;
use super::{Database, DatabaseBackend, conflict_stage};
use crate::Error;
use crate::error::from_engine;

impl Database {
    /// Settles conflicted columns of live rows with the values that `rule` chooses.
    ///
    /// `rule` receives the table, the column and every retained value. A column stays conflicted
    /// if the rule returns `None`. Databases with the same history create the same changes, so
    /// two of them can settle one conflict without a new one. `rule` must not depend on the
    /// order of the values. Returns the number of changed rows.
    ///
    /// # Errors
    ///
    /// Returns an error if the rows cannot be read or the resolutions cannot be stored.
    pub async fn settle_conflicts<F>(&self, rule: F) -> Result<usize, Error>
    where
        F: Fn(&str, &str, &[Value]) -> Option<Value> + Copy + Send + Sync + 'static,
    {
        let settle = async {
            Ok::<_, EngineError>(with_engine!(self, |engine| {
                let mut settled = 0;
                for table in conflict_stage(|| engine.table_names()).await? {
                    let units = engine
                        .read_transaction(|codec, tx| {
                            let table = table.clone();
                            Box::pin(async move {
                                let view = conflict_stage(|| codec.observe_table_state(tx, &table))
                                    .await?;
                                let mut units = Vec::new();
                                for row in view.rows.into_iter().filter(|row| !row.deleted) {
                                    let assignments = row
                                        .conflicts
                                        .into_iter()
                                        .filter_map(|(column, values)| {
                                            rule(&table, &column, &values)
                                                .map(|value| (column, value))
                                        })
                                        .collect::<Vec<_>>();
                                    if assignments.is_empty() {
                                        continue;
                                    }
                                    let state = codec
                                        .resolve_history_group(tx, &table, &row.id, &assignments)
                                        .await?;
                                    let metadata =
                                        codec.export_metadata(tx, &table, row.id).await?;
                                    let key = SyncKey::Row {
                                        table: table.clone(),
                                        row: row.id,
                                    };
                                    units.push(SyncStateUnit::from_codec(
                                        codec, key, state, metadata,
                                    )?);
                                }
                                Ok(units)
                            })
                        })
                        .await?;
                    if !units.is_empty() {
                        settled += units.len();
                        conflict_stage(|| apply_sync_state_batch_for(engine, units)).await?;
                    }
                }
                settled
            }))
        };
        settle.await.map_err(from_engine)
    }
}
