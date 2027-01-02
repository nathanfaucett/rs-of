use core::fmt;
use std::io;

use engine::Engine;
use engine_automerge::AutomergeRowCodec;
use engine_redb::{ExclusiveGuard, RedbKernel};
use history::HistoryRevision;

use super::{Database, DatabaseBackend, conflict_stage};
use crate::Error;
use crate::error::from_engine;

/// Sole access to a native database, from [`Database::exclusive_history`].
pub struct ExclusiveHistory<'a>(ExclusiveGuard<'a, Engine<RedbKernel, AutomergeRowCodec>>);

impl fmt::Debug for ExclusiveHistory<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExclusiveHistory").finish_non_exhaustive()
    }
}

impl ExclusiveHistory<'_> {
    /// Reads the revision that no write can change while this access exists.
    ///
    /// # Errors
    ///
    /// Returns an error if the summary read fails.
    pub async fn revision(&self) -> Result<HistoryRevision, Error> {
        conflict_stage(|| history::history_revision_for(&*self.0))
            .await
            .map_err(from_engine)
    }

    /// Refuses every later operation. `Database::retire_and_remove` then removes the file.
    pub fn retire(self) {
        self.0.retire();
    }
}

impl Database {
    /// Aborts sync sessions, waits for running operations, then excludes all others.
    /// This lets an owner check the history and retire the database as one step.
    ///
    /// # Errors
    ///
    /// Returns an error if the database is retired, hosted or not native.
    pub async fn exclusive_history(&self) -> io::Result<ExclusiveHistory<'_>> {
        match &self.backend {
            DatabaseBackend::File(resource) => resource.exclusive().await.map(ExclusiveHistory),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a native resource",
            )),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a native resource",
            )),
        }
    }
}
