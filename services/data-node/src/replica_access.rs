use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use db::Store;
use of_model::id::Id;

use crate::account_stores::ACCOUNT_STORES;

/// The outcome of one authorization check. Only `Denied` is terminal for replication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Granted,
    Denied,
    /// The policy cannot be read now. Retry.
    Unavailable,
}

impl Access {
    pub fn require(self, resource: &str) -> io::Result<()> {
        let (kind, reason) = match self {
            Self::Granted => return Ok(()),
            Self::Denied => (io::ErrorKind::PermissionDenied, "is not authorized"),
            Self::Unavailable => (io::ErrorKind::Interrupted, "authorization is unavailable"),
        };
        Err(io::Error::new(kind, format!("{resource} {reason}")))
    }
}

/// Remembers that one session lost its policy. Lower layers report every refused check as denied,
/// so the session owner restores the retryable kind, and the session sends no denial to its peer.
#[derive(Clone, Default)]
pub struct SessionAccess(Arc<AtomicBool>);

impl SessionAccess {
    pub fn record(&self, access: Access) -> Access {
        if access == Access::Unavailable {
            self.0.store(true, Ordering::Release);
        }
        if self.0.load(Ordering::Acquire) {
            Access::Unavailable
        } else {
            access
        }
    }

    pub fn classify<T>(&self, result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| {
            if self.0.load(Ordering::Acquire) {
                io::Error::new(io::ErrorKind::Interrupted, error)
            } else {
                error
            }
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize, serde::Deserialize)]
pub struct ReplicaResource {
    pub owner_subject: String,
    pub application_id: String,
    pub kind: String,
    pub resource_id: String,
}

/// Data that a Node holds and that its Sync Rule can exclude.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum LocalCopy {
    Resource(ReplicaResource),
    Accounts(Store),
}

pub fn valid_copy(copy: &LocalCopy) -> bool {
    match copy {
        LocalCopy::Resource(resource) => valid_resource(resource),
        LocalCopy::Accounts(store) => ACCOUNT_STORES.contains(store),
    }
}

pub fn valid_resource(resource: &ReplicaResource) -> bool {
    matches!(resource.kind.as_str(), "sql" | "kv" | "filesystem")
        && [
            &resource.owner_subject,
            &resource.application_id,
            &resource.resource_id,
        ]
        .into_iter()
        .all(|id| id.parse::<Id>().is_ok_and(|id| !id.is_nil()))
}

#[cfg(test)]
mod tests {
    use super::{Access, SessionAccess};

    #[test]
    fn a_session_that_lost_its_policy_stays_retryable() {
        let session = SessionAccess::default();
        assert_eq!(session.record(Access::Granted), Access::Granted);
        assert_eq!(session.record(Access::Unavailable), Access::Unavailable);
        // The session sends no denial to its peer after it lost its policy.
        assert_eq!(session.record(Access::Denied), Access::Unavailable);
        let error = session
            .classify::<()>(Err(std::io::ErrorKind::PermissionDenied.into()))
            .expect_err("classified failure");
        assert!(!crate::sync_limits::is_terminal(&error));
    }
}
