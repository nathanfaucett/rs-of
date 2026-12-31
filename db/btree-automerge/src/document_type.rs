use core::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DocumentType {
    Summary = 0,
    Snapshot = 1,
    Incremental = 2,
}

impl fmt::Display for DocumentType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Summary => write!(f, "Summary"),
            Self::Snapshot => write!(f, "Snapshot"),
            Self::Incremental => write!(f, "Incremental"),
        }
    }
}

impl DocumentType {
    #[must_use]
    pub const fn is_summary(self) -> bool {
        matches!(self, Self::Summary)
    }

    #[must_use]
    pub const fn is_snapshot(self) -> bool {
        matches!(self, Self::Snapshot)
    }

    #[must_use]
    pub const fn is_incremental(self) -> bool {
        matches!(self, Self::Incremental)
    }
}
