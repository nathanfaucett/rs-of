//! What one peer still needs from one Replica, retained across sync sessions.

use std::{
    io,
    sync::{Arc, Weak},
};

use ofdb_sql::Database;
use ofdb_sql::history::{RangeCursor, SyncSelection};
use ofdb_sync::{ChangeSubscription, ChangeWork};

/// Both the initiator and the responder of a session own one per peer and Replica.
#[derive(Default)]
pub(crate) struct PeerCheckpoint {
    sql: Option<SqlCheckpoint>,
    pub(crate) kv_changes: Option<ChangeSubscription>,
}

struct SqlCheckpoint {
    database: Weak<Database>,
    changes: ChangeSubscription,
    pass: Option<ChangeWork>,
    cursor: RangeCursor,
}

impl PeerCheckpoint {
    /// Returns the selection and resume cursor of the current pass. A pass keeps its
    /// captured work until [`Self::complete`], so a resumed session skips no row.
    pub(crate) async fn begin(
        &mut self,
        database: &Arc<Database>,
        resource: &str,
        peer: &str,
    ) -> io::Result<(SyncSelection, &mut RangeCursor)> {
        let opened = Arc::downgrade(database);
        // A reopened Replica has a new change history, so nothing retained applies to it.
        if !self
            .sql
            .as_ref()
            .is_some_and(|sql| sql.database.ptr_eq(&opened))
        {
            self.sql = Some(SqlCheckpoint {
                database: opened,
                changes: database.sync_changes()?,
                pass: None,
                cursor: RangeCursor::new(resource, peer, "all"),
            });
        }
        let sql = self.sql.as_mut().expect("SQL checkpoint was just set");
        let work = sql.pass.get_or_insert_with(|| sql.changes.pending());
        let selection = database
            .committed_invalidations(work)
            .await
            .map_err(io::Error::other)?;
        Ok((selection, &mut sql.cursor))
    }

    /// Records that the peer holds everything captured by the current pass.
    pub(crate) fn complete(&mut self) {
        if let Some(sql) = self.sql.as_mut()
            && let Some(work) = sql.pass.take()
        {
            sql.changes.acknowledge(&work);
        }
    }
}

#[cfg(test)]
#[path = "peer_checkpoint_tests.rs"]
mod tests;
