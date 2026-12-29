use std::{
    ops::Bound,
    sync::{Arc, Mutex},
};

use btree::{BTreeError, BTreeResult};
use futures::{Stream, TryStreamExt, stream};

use crate::database::{Database, Table};

#[derive(Debug)]
pub struct ReadTransaction {
    database: Database,
    revision: Arc<Mutex<Option<u64>>>,
}

impl ReadTransaction {
    pub(crate) fn new(database: Database) -> Self {
        Self {
            database,
            revision: Arc::new(Mutex::new(None)),
        }
    }

    async fn range_page(
        &self,
        table: &str,
        lower: Bound<&Vec<u8>>,
        upper: Bound<&Vec<u8>>,
    ) -> BTreeResult<Table> {
        let expected = *self.revision.lock().expect("indexeddb read revision lock");
        let (observed, page) = self
            .database
            .range_page(table, lower, upper, expected)
            .await?;
        let mut revision = self.revision.lock().expect("indexeddb read revision lock");
        match *revision {
            None => *revision = Some(observed),
            Some(previous) if previous != observed => return Err(BTreeError::Conflict),
            Some(_) => {}
        }
        drop(revision);
        Ok(page)
    }

    pub async fn get(&self, name: &str, key: &[u8]) -> BTreeResult<Option<Vec<u8>>> {
        let key = key.to_vec();
        let page = self
            .range_page(name, Bound::Included(&key), Bound::Included(&key))
            .await?;
        Ok(page.into_values().next())
    }

    pub fn range(
        &self,
        name: &str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + use<> {
        let database = self.database.clone();
        let revision = Arc::clone(&self.revision);
        let table = name.to_owned();
        stream::try_unfold(Some((range, None::<Vec<u8>>)), move |state| {
            let database = database.clone();
            let revision = Arc::clone(&revision);
            let table = table.clone();
            async move {
                let Some((range, last)) = state else {
                    return Ok(None);
                };
                let lower = last.as_ref().map_or(range.0.as_ref(), Bound::Excluded);
                let upper = range.1.as_ref();
                if let (
                    Bound::Included(start) | Bound::Excluded(start),
                    Bound::Included(end) | Bound::Excluded(end),
                ) = (lower, upper)
                    && (start > end
                        || (start == end
                            && !matches!((lower, upper), (Bound::Included(_), Bound::Included(_)))))
                {
                    return Ok(None);
                }
                let expected = *revision.lock().expect("indexeddb read revision lock");
                let (observed, page) = database.range_page(&table, lower, upper, expected).await?;
                {
                    let mut pinned = revision.lock().expect("indexeddb read revision lock");
                    match *pinned {
                        None => *pinned = Some(observed),
                        Some(previous) if previous != observed => {
                            return Err(BTreeError::Conflict);
                        }
                        Some(_) => {}
                    }
                }
                if page.is_empty() {
                    return Ok(None);
                }
                let next = if page.len() == 128 {
                    let (last, _) = page.last_key_value().expect("full range page");
                    Some((range, Some(last.clone())))
                } else {
                    None
                };
                Ok(Some((stream::iter(page.into_iter().map(Ok)), next)))
            }
        })
        .try_flatten()
    }
}
