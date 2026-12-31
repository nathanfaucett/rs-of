//! What one replica peer held at the end of the last completed round. It survives reloads, so
//! a later round compares only the rows that changed since.

use std::collections::BTreeMap;

use engine::EngineError;
use history::{HistoryRevision, StateDigest, SyncKey, SyncSelection};
use serde::{Deserialize, Serialize};

use super::Database;
use super::staged_history::{Manifest, revision_of};
use crate::{Error, error::from_engine};

#[derive(Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Checkpoint {
    /// Who recorded it. A scope keeps one entry, which the next owner replaces.
    owner: Vec<u8>,
    /// The peer's own position in its change history, if it issues one.
    pub(super) cursor: Option<String>,
    rows: Manifest,
}

/// The rows of `current` that `frontier` does not hold in the same state.
fn changed(frontier: &Manifest, current: &Manifest) -> SyncSelection {
    let differs =
        |from: &Manifest, key: &SyncKey, digest: &StateDigest| from.get(key) != Some(digest);
    let mut rows = current
        .iter()
        .filter(|(key, digest)| differs(frontier, key, digest))
        .map(|(key, _)| key.clone())
        .collect::<Vec<_>>();
    rows.extend(
        frontier
            .keys()
            .filter(|key| !current.contains_key(key))
            .cloned(),
    );
    SyncSelection::Selected {
        tables: Vec::new(),
        rows,
    }
}

impl Checkpoint {
    pub(super) const fn new(owner: Vec<u8>, cursor: Option<String>, rows: Manifest) -> Self {
        Self {
            owner,
            cursor,
            rows,
        }
    }

    pub(super) fn owned_by(&self, owner: &[u8]) -> bool {
        self.owner == owner
    }

    /// The revision that both replicas held.
    pub(super) fn revision(&self) -> HistoryRevision {
        revision_of(&self.rows)
    }

    /// The rows that changed here since the checkpoint.
    pub(super) fn selection(&self, current: &BTreeMap<SyncKey, StateDigest>) -> SyncSelection {
        changed(&self.rows, current)
    }
}

/// Identifies one peer relationship. Its parts never collide with the empty restore tag key.
pub(super) fn checkpoint_key(parts: &[&str]) -> Vec<u8> {
    let mut key = Vec::new();
    for part in parts {
        key.extend((part.len() as u64).to_le_bytes());
        key.extend(part.as_bytes());
    }
    key
}

impl Database {
    /// An unreadable checkpoint is absent: the next round compares everything.
    pub(super) async fn checkpoint(&self, key: &[u8]) -> Result<Option<Checkpoint>, Error> {
        let bytes = match &self.backend {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            super::DatabaseBackend::IndexedDb(engine) => {
                history::sync_frontier_for(engine, key).await
            }
            #[cfg(feature = "in-memory")]
            super::DatabaseBackend::InMemory(engine) => {
                history::sync_frontier_for(engine, key).await
            }
            #[cfg(feature = "redb")]
            super::DatabaseBackend::File(_) => {
                Err(EngineError::Unsupported("local replica checkpoint"))
            }
        }
        .map_err(from_engine)?;
        Ok(bytes.and_then(|bytes| postcard::from_bytes(&bytes).ok()))
    }

    pub(super) async fn save_checkpoint(
        &self,
        key: &[u8],
        checkpoint: &Checkpoint,
    ) -> Result<(), Error> {
        let bytes = postcard::to_allocvec(checkpoint)
            .map_err(|error| from_engine(EngineError::custom(error.to_string())))?;
        match &self.backend {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            super::DatabaseBackend::IndexedDb(engine) => {
                Box::pin(history::save_sync_frontier_for(engine, key, bytes)).await
            }
            #[cfg(feature = "in-memory")]
            super::DatabaseBackend::InMemory(engine) => {
                Box::pin(history::save_sync_frontier_for(engine, key, bytes)).await
            }
            #[cfg(feature = "redb")]
            super::DatabaseBackend::File(_) => {
                Err(EngineError::Unsupported("local replica checkpoint"))
            }
        }
        .map_err(from_engine)
    }
}
