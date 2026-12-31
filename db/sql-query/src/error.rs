#[cfg(not(feature = "std"))]
use alloc::string::String;

use core::{error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum QueryErrorKind {
    Validation = 1,
    Rejected = 2,
    Unsupported = 3,
    Storage = 4,
    Internal = 5,
    Transport = 6,
    Protocol = 7,
    Timeout = 8,
    LimitExceeded = 9,
    /// Another commit replaced the snapshot. Nothing was applied, so run the work again.
    Conflict = 10,
}

impl QueryErrorKind {
    #[must_use]
    pub const fn from_wire(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Validation),
            2 => Some(Self::Rejected),
            3 => Some(Self::Unsupported),
            4 => Some(Self::Storage),
            5 => Some(Self::Internal),
            6 => Some(Self::Transport),
            7 => Some(Self::Protocol),
            8 => Some(Self::Timeout),
            9 => Some(Self::LimitExceeded),
            10 => Some(Self::Conflict),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError {
    pub kind: QueryErrorKind,
    pub message: String,
    commit_outcome_unknown: bool,
}

impl QueryError {
    pub fn new(kind: QueryErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            commit_outcome_unknown: false,
        }
    }

    /// Marks an error returned by a failed transaction commit attempt.
    #[must_use]
    pub const fn with_unknown_commit_outcome(mut self) -> Self {
        self.commit_outcome_unknown = true;
        self
    }

    /// Whether the commit attempt failed without confirming the durable outcome.
    #[must_use]
    pub const fn commit_outcome_unknown(&self) -> bool {
        self.commit_outcome_unknown
    }
}

impl Error for QueryError {}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
