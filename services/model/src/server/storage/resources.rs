#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

use serde::Deserialize;
use serde::Serialize;

use crate::id::Id;
use crate::storage::database_resource::DatabaseId;
use crate::storage::resource_catalog::ResourceKind;

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct CreateResourceRequest {
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnsureDatabaseRequest {
    /// Case-sensitive application-chosen identity; 1–128 UTF-8 bytes.
    #[cfg_attr(feature = "utoipa", schema(min_length = 1, max_length = 128))]
    pub creation_key: String,
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileSystemResourceResponse {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DatabaseDetailResponse {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub id: DatabaseId,
    pub name: Option<String>,
    pub application_id: String,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "utoipa", into_params(parameter_in = Query))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageInventoryQuery {
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub user_id: Id,
    #[cfg_attr(feature = "utoipa", param(value_type = String))]
    pub application_id: Id,
    #[serde(default)]
    pub offset: u32,
    #[serde(default = "default_inventory_limit")]
    pub limit: u32,
}

const fn default_inventory_limit() -> u32 {
    50
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ResourceMemberRole {
    ReadOnly,
    ReadWrite,
}

// Invite lifecycle of one grant.
//
// `pending`: the owner granted a subject and a role with no key material.
// `keyed`: the member submitted its public key into its own grant.
// `ready`: the owner stored the wrapped vault key for the member.
// `claimed`: the member accepted and completed the flow.
//
// Revocation deletes the grant from every state.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ResourceGrantState {
    Pending,
    Keyed,
    Ready,
    Claimed,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ResourceListEntry {
    pub id: String,
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_role: Option<ResourceMemberRole>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct StorageInventoryEntry {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub id: String,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub resource_type: ResourceKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_role: Option<ResourceMemberRole>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct StorageInventoryResponse {
    pub items: Vec<StorageInventoryEntry>,
    pub offset: u32,
    pub limit: u32,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FileSystemDetailResponse {
    pub id: String,
    pub name: Option<String>,
    pub application_id: String,
}
