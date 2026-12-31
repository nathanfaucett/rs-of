use std::{collections::BTreeMap, ops::Bound};

use btree::{BTreeRead, BTreeResult, BTreeTransaction, CommitOrigin, StorageInvalidation};
use futures::{Stream, TryStreamExt, future::Either};
use js_sys::Array;
use wasm_bindgen::JsValue;

use crate::{ByteBTree, Database, Transaction};

type Range = (Bound<Vec<u8>>, Bound<Vec<u8>>);

#[derive(Debug)]
struct StagedTable {
    desired_present: Option<bool>,
    transaction: Transaction,
}

/// Pins reads to one revision and commits writes to multiple tables atomically.
#[derive(Debug)]
pub struct WriteTransaction {
    database: Database,
    revision: u64,
    tables: BTreeMap<String, StagedTable>,
}

impl WriteTransaction {
    pub async fn begin(database: Database) -> BTreeResult<Self> {
        let revision = database.inspect_revision(core::convert::identity).await?;
        Ok(Self {
            database,
            revision,
            tables: BTreeMap::new(),
        })
    }

    fn stage_table(&mut self, name: &str) -> &mut StagedTable {
        use std::collections::btree_map::Entry;

        match self.tables.entry(name.to_owned()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let tree = ByteBTree::new(self.database.clone(), name);
                entry.insert(StagedTable {
                    desired_present: None,
                    transaction: Transaction::at_revision(tree, self.revision),
                })
            }
        }
    }

    pub fn ensure_table(&mut self, name: &str) {
        self.stage_table(name).desired_present = Some(true);
    }

    pub async fn drop_table(&mut self, name: &str) -> BTreeResult<()> {
        let table = self.stage_table(name);
        table
            .transaction
            .remove_range(..)
            .try_for_each(|_| std::future::ready(Ok(())))
            .await?;
        table.desired_present = Some(false);
        Ok(())
    }

    pub async fn get(&self, name: &str, key: &[u8]) -> BTreeResult<Option<Vec<u8>>> {
        let key = key.to_vec();
        match self.tables.get(name) {
            Some(table) => table.transaction.get(&key).await,
            None => {
                ByteBTree::new(self.database.clone(), name)
                    .read(&key, Some(self.revision))
                    .await
            }
        }
    }

    pub fn range(
        &self,
        name: &str,
        range: Range,
    ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> {
        match self.tables.get(name) {
            Some(table) => Either::Left(table.transaction.range(range)),
            None => Either::Right(
                ByteBTree::new(self.database.clone(), name).pages(range, Some(self.revision)),
            ),
        }
    }

    pub async fn put(&mut self, name: &str, key: Vec<u8>, value: Vec<u8>) -> BTreeResult<()> {
        let table = self.stage_table(name);
        table.transaction.insert(key, value).await?;
        table.desired_present = Some(true);
        Ok(())
    }

    pub async fn remove(&mut self, name: &str, key: &[u8]) -> BTreeResult<Option<Vec<u8>>> {
        self.stage_table(name)
            .transaction
            .remove(&key.to_vec())
            .await
    }

    pub async fn commit(self) -> BTreeResult<()> {
        self.commit_with_origin(CommitOrigin::LocalClient, |_| true, |_, _| true, |raw| raw)
            .await
    }

    pub async fn commit_with_origin<FT, FR, FM>(
        self,
        origin: CommitOrigin,
        is_logical_table: FT,
        is_logical_record: FR,
        map_invalidations: FM,
    ) -> BTreeResult<()>
    where
        FT: Fn(&str) -> bool,
        FR: Fn(&str, &[u8]) -> bool,
        FM: FnOnce(Vec<StorageInvalidation>) -> Vec<StorageInvalidation> + 'static,
    {
        self.database.check_open()?;
        let tables = Array::new();
        let records = Array::new();
        for (name, table) in self.tables {
            table
                .transaction
                .append_changes_filtered(&records, |t, k| is_logical_record(t, k));
            if let Some(present) = table.desired_present {
                let change = Array::new();
                change.push(&name.as_str().into());
                change.push(&JsValue::from_bool(present));
                change.push(&JsValue::from_bool(is_logical_table(&name)));
                tables.push(&change);
            }
        }
        if tables.length() == 0 && records.length() == 0 {
            return Ok(());
        }
        self.database
            .apply_with_origin(
                self.revision,
                tables,
                records,
                true,
                origin,
                map_invalidations,
            )
            .await
    }
}
