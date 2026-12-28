use std::{collections::BTreeMap, ops::Bound};

use btree::{BTreeRead, BTreeResult, BTreeTransaction, StorageInvalidation};
use futures::{Stream, TryStreamExt, future::Either};
use js_sys::Array;
use wasm_bindgen::JsValue;

use crate::{ByteBTree, Database, Transaction};

type Range = (Bound<Vec<u8>>, Bound<Vec<u8>>);

#[derive(Debug)]
struct StagedTable {
    original: bool,
    present: bool,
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

    async fn stage_table(&mut self, name: &str) -> BTreeResult<&mut StagedTable> {
        use std::collections::btree_map::Entry;

        match self.tables.entry(name.to_owned()) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let original = self.database.has_table(name, self.revision).await?;
                let tree = ByteBTree::new(self.database.clone(), name);
                Ok(entry.insert(StagedTable {
                    original,
                    present: original,
                    transaction: Transaction::at_revision(tree, self.revision),
                }))
            }
        }
    }

    pub async fn ensure_table(&mut self, name: &str) -> BTreeResult<()> {
        self.stage_table(name).await?.present = true;
        Ok(())
    }

    pub async fn drop_table(&mut self, name: &str) -> BTreeResult<()> {
        let table = self.stage_table(name).await?;
        table
            .transaction
            .remove_range(..)
            .try_for_each(|_| std::future::ready(Ok(())))
            .await?;
        table.present = false;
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
        let table = self.stage_table(name).await?;
        table.transaction.insert(key, value).await?;
        table.present = true;
        Ok(())
    }

    pub async fn remove(&mut self, name: &str, key: &[u8]) -> BTreeResult<Option<Vec<u8>>> {
        self.stage_table(name)
            .await?
            .transaction
            .remove(&key.to_vec())
            .await
    }

    pub async fn commit(self) -> BTreeResult<()> {
        self.database.check_open()?;
        let tables = Array::new();
        let records = Array::new();
        let mut invalidations = Vec::new();
        for (name, table) in self.tables {
            table
                .transaction
                .append_changes(&records, &mut invalidations);
            if table.original != table.present {
                let change = Array::new();
                change.push(&name.as_str().into());
                change.push(&JsValue::from_bool(table.present));
                tables.push(&change);
                invalidations.push(StorageInvalidation::Table(name));
            }
        }
        if invalidations.is_empty() {
            return Ok(());
        }
        self.database
            .apply(self.revision, tables, records, invalidations)
            .await
    }
}
