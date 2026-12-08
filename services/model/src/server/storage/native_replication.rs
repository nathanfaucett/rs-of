#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

use serde::{Deserialize, Serialize};

use crate::{
    id::Id, server::storage::selection::Selection, storage::resource_catalog::ResourceKind,
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReplicationChallengeResponse {
    pub challenge: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReplicationPolicyRequest {
    pub endpoint_id: String,
    pub challenge: String,
    pub signature: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReplicationDevice {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub device_id: Id,
    pub endpoint_id: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReplicationResource {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub user_id: Id,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub application_id: Id,
    pub resource_kind: ResourceKind,
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub resource_id: Id,
    pub deleted: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReplicationPolicyResponse {
    pub device: NativeReplicationDevice,
    pub devices: Vec<NativeReplicationDevice>,
    pub resources: Vec<NativeReplicationResource>,
    pub selections: Vec<Selection>,
}
