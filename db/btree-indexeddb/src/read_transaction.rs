use std::{
    ops::Bound,
    sync::{Arc, Mutex},
};

use btree::BTreeResult;
use futures::Stream;

use crate::database::Database;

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

    pub async fn get(&self, name: &str, key: &[u8]) -> BTreeResult<Option<Vec<u8>>> {
        let key = key.to_vec();
        let (page, _) = self
            .database
            .pinned_page(
                name,
                Bound::Included(&key),
                Bound::Included(&key),
                &self.revision,
            )
            .await?;
        Ok(page.into_values().next())
    }

    pub fn range(
        &self,
        name: &str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + use<> {
        self.database
            .pages(name.to_owned(), range, Arc::clone(&self.revision))
    }
}
