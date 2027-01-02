#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

use serde::{Deserialize, Serialize};

use crate::id::Id;

/// What a Node gets. If both lists have entries, a Resource must match both.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncRule {
    /// Chosen Applications. Empty means every Application.
    #[cfg_attr(feature = "utoipa", schema(value_type = Vec<String>))]
    pub applications: Vec<Id>,
    /// Chosen Users. Empty means every User.
    #[cfg_attr(feature = "utoipa", schema(value_type = Vec<String>))]
    pub users: Vec<Id>,
}

/// A trusted Node of the Installation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Device {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub id: Id,
    /// Public key of the Node.
    pub public_key: String,
    pub name: String,
    pub rule: SyncRule,
    /// Whether the services use this Node. It cannot be limited or removed.
    pub services_node: bool,
    /// Whether the Node still holds data that its Sync Rule does not include. It frees the data
    /// when another Node holds a copy. Absent until the Node reports for its current rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "utoipa", schema(nullable = false))]
    pub holds_data_outside_rule: Option<bool>,
    /// Whether the Node has the same accounts, permissions and sign-in keys as the Node that the
    /// services use. Absent for a Node with a Sync Rule, before the Node reports, or if the
    /// services keep the accounts outside their Node.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "utoipa", schema(nullable = false))]
    pub has_current_accounts: Option<bool>,
}

/// The new Node that used an invitation and waits for confirmation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DeviceRequest {
    /// Compare this key with the key that the new Node shows.
    pub public_key: String,
    pub name: String,
}

/// An open invitation. Its ID becomes the device ID.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DeviceInvitation {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub id: Id,
    /// Unix time in seconds.
    pub expires_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "utoipa", schema(nullable = false))]
    pub request: Option<DeviceRequest>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DeviceList {
    pub devices: Vec<Device>,
    pub invitations: Vec<DeviceInvitation>,
}

/// A new one-time invitation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct InviteDeviceResponse {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub id: Id,
    /// Give this code to the new Node. It is not shown again.
    pub invitation: String,
    /// Unix time in seconds.
    pub expires_at: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfirmDeviceRequest {
    /// The key that the person compared.
    pub public_key: String,
    pub rule: SyncRule,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameDeviceRequest {
    pub name: String,
}
