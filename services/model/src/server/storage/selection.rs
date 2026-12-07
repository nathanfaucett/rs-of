#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::{id::Id, storage::database_resource::DatabaseId};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SqlSelection {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub device_id: Id,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub user_id: Id,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub application_id: Id,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub resource_id: DatabaseId,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct SqlSelectionListResponse {
    pub items: Vec<SqlSelection>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "utoipa", into_params(parameter_in = Query))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SqlSelectionQuery {
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub device_id: Id,
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub user_id: Id,
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub application_id: Id,
}
