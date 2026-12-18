#[cfg(not(feature = "std"))]
use alloc::string::String;

use serde::{Deserialize, Serialize};

use crate::id::Id;

pub type DatabaseId = Id;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DatabaseResource {
    pub id: DatabaseId,
    pub name: Option<String>,
}
