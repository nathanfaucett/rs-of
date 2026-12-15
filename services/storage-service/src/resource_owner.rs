use of_model::{id::Id, storage::namespace::StorageNamespace};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ResourceOwner {
    pub user_sub: String,
    pub application_id: Id,
}

impl StorageNamespace for ResourceOwner {
    fn user_sub(&self) -> &str {
        &self.user_sub
    }

    fn application_id(&self) -> Id {
        self.application_id
    }
}
