#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::{id::Id, storage::resource_catalog::ResourceKind};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub device_id: Id,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub user_id: Id,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub application_id: Id,
    pub resource_kind: ResourceKind,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub resource_id: Id,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ReplicaReadiness {
    Unknown,
    Pending,
    Incomplete,
    ProviderRequired,
    Local,
    Synchronized,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectionReadiness {
    pub resource_kind: ResourceKind,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub resource_id: Id,
    pub readiness: ReplicaReadiness,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct SelectionListResponse {
    pub items: Vec<Selection>,
    pub readiness: Vec<SelectionReadiness>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "utoipa", into_params(parameter_in = Query))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(
    clippy::struct_field_names,
    reason = "API field names follow domain terminology with _id suffix"
)]
pub struct SelectionQuery {
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub device_id: Id,
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub user_id: Id,
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub application_id: Id,
}
