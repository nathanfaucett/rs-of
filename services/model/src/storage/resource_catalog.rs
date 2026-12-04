use core::fmt;

#[cfg(not(feature = "std"))]
use alloc::string::String;

use serde::{Deserialize, Serialize};

use crate::storage::namespace::StorageNamespace;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum ResourceKind {
    #[default]
    Sql,
    Kv,
    FileSystem,
}

impl ResourceKind {
    #[must_use]
    pub const fn policy_kind(self) -> &'static str {
        match self {
            Self::Sql => "sql",
            Self::Kv => "kv",
            Self::FileSystem => "filesystem",
        }
    }

    #[must_use]
    pub const fn storage_audience(self) -> &'static str {
        match self {
            Self::Sql => "storage:databases",
            Self::Kv => "storage:kv",
            Self::FileSystem => "storage:filesystems",
        }
    }
}

impl fmt::Display for ResourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.policy_kind())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceIdentity {
    pub kind: ResourceKind,
    pub id: String,
}

pub trait ResourceCatalog {
    fn contains(
        &self,
        namespace: &dyn StorageNamespace,
        resource: &ResourceIdentity,
    ) -> impl Future<Output = Result<bool, String>>;
}
