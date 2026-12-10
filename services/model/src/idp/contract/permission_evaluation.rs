#[cfg(not(feature = "std"))]
use alloc::string::String;

use serde::{Deserialize, Serialize};

use crate::id::Id;

pub const MANAGEMENT_UI_APPLICATION_URI: &str = "of:management";
// Retained OAuth audience for the Management API; not the browser Application URI.
pub const MANAGEMENT_APPLICATION_URI: &str = "idp-management";
pub const MANAGEMENT_POLICY_ADMINISTRATION_SCOPE: &str = "management.policy.administer";
pub const MANAGEMENT_PERMISSION_EVALUATE_SCOPE: &str = "management.permission.evaluate";
// Reserved policy namespace, never an IdP Application. Application APIs must reject it.
pub const INSTALLATION_POLICY_ID: Id = Id::nil();

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum PermissionSubject {
    User {
        #[cfg_attr(feature = "utoipa", schema(value_type = String))]
        id: Id,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum IdentityAction {
    ClientsRead,
    ClientsRegister,
    ClientsCreate,
    ClientsUpdate,
    ClientsDelete,
    InfrastructureClientsRead,
    InfrastructureClientsCreate,
    InfrastructureClientsUpdate,
    InfrastructureClientsDelete,
    ApplicationsRead,
    ApplicationsCreate,
    ApplicationsUpdate,
    ApplicationsDelete,
    UsersRead,
    UsersCreate,
    UsersUpdate,
    UsersDelete,
    UsersResetPassword,
    UsersMfa,
    UsersBlock,
    ConsentsRead,
    ConsentsRevoke,
    KeysRead,
    KeysRotate,
    KeysRevoke,
    DevicesRead,
    DevicesEnroll,
    DevicesRename,
    DevicesRevoke,
    DeviceRestrictionsRead,
    DeviceRestrictionsUpdate,
    DevicePairingRead,
    DevicePairingUpdate,
    IdpSecuritySync,
    ManagementSecuritySync,
    StorageCatalogRead,
    StorageSelectionManage,
}

impl IdentityAction {
    #[must_use]
    pub const fn permission(self) -> &'static str {
        match self {
            Self::ClientsRead => "idp.clients.read",
            Self::ClientsRegister => "idp.clients.register",
            Self::ClientsCreate => "idp.clients.create",
            Self::ClientsUpdate => "idp.clients.update",
            Self::ClientsDelete => "idp.clients.delete",
            Self::InfrastructureClientsRead => "idp.infrastructure_clients.read",
            Self::InfrastructureClientsCreate => "idp.infrastructure_clients.create",
            Self::InfrastructureClientsUpdate => "idp.infrastructure_clients.update",
            Self::InfrastructureClientsDelete => "idp.infrastructure_clients.delete",
            Self::ApplicationsRead => "idp.applications.read",
            Self::ApplicationsCreate => "idp.applications.create",
            Self::ApplicationsUpdate => "idp.applications.update",
            Self::ApplicationsDelete => "idp.applications.delete",
            Self::UsersRead => "idp.users.read",
            Self::UsersCreate => "idp.users.create",
            Self::UsersUpdate => "idp.users.update",
            Self::UsersDelete => "idp.users.delete",
            Self::UsersResetPassword => "idp.users.reset_password",
            Self::UsersMfa => "idp.users.mfa",
            Self::UsersBlock => "idp.users.block",
            Self::ConsentsRead => "idp.consents.read",
            Self::ConsentsRevoke => "idp.consents.revoke",
            Self::KeysRead => "idp.keys.read",
            Self::KeysRotate => "idp.keys.rotate",
            Self::KeysRevoke => "idp.keys.revoke",
            Self::DevicesRead => "management.devices.read",
            Self::DevicesEnroll => "management.devices.enroll",
            Self::DevicesRename => "management.devices.rename",
            Self::DevicesRevoke => "management.devices.revoke",
            Self::DeviceRestrictionsRead => "management.device_restrictions.read",
            Self::DeviceRestrictionsUpdate => "management.device_restrictions.update",
            Self::DevicePairingRead => "management.device_pairing.read",
            Self::DevicePairingUpdate => "management.device_pairing.update",
            Self::IdpSecuritySync => "idp.security.sync",
            Self::ManagementSecuritySync => "management.security.sync",
            Self::StorageCatalogRead => "storage.catalog.read",
            Self::StorageSelectionManage => "storage.selection.manage",
        }
    }

    #[must_use]
    pub const fn application_scoped(self) -> bool {
        matches!(
            self,
            Self::ClientsRead | Self::ClientsCreate | Self::ClientsUpdate | Self::ClientsDelete
        )
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "scope", rename_all = "camelCase", deny_unknown_fields)]
pub enum PermissionTarget {
    Application {
        #[serde(rename = "applicationId")]
        #[cfg_attr(feature = "utoipa", schema(value_type = String))]
        application_id: Id,
        resource: IdentityResource,
    },
    Installation {
        resource: IdentityResource,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum IdentityResource {
    Client {
        #[serde(rename = "clientId")]
        client_id: Option<String>,
    },
    Application {
        #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>))]
        id: Option<Id>,
    },
    User {
        #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>))]
        id: Option<Id>,
    },
    Consent {
        #[serde(rename = "userId")]
        #[cfg_attr(feature = "utoipa", schema(value_type = String))]
        user_id: Id,
        #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>))]
        id: Option<Id>,
    },
    ClientKeys {
        #[serde(rename = "clientId")]
        client_id: String,
    },
    Device {
        #[cfg_attr(feature = "utoipa", schema(value_type = Option<String>))]
        id: Option<Id>,
    },
    DevicePairing,
    IdpSecurity,
    ManagementSecurity,
    StorageCatalog,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionEvaluationRequest {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub request_id: Id,
    pub subject: PermissionSubject,
    pub action: IdentityAction,
    pub target: PermissionTarget,
}

impl PermissionEvaluationRequest {
    #[allow(
        clippy::match_same_arms,
        reason = "keep each action and resource validity rule explicit"
    )]
    #[must_use]
    pub const fn policy_namespace(&self) -> Option<Id> {
        use IdentityAction as A;
        let resource = match &self.target {
            PermissionTarget::Application { resource, .. }
            | PermissionTarget::Installation { resource } => resource,
        };
        let valid = match (self.action, resource) {
            (
                A::ClientsRegister
                | A::ClientsCreate
                | A::ClientsRead
                | A::InfrastructureClientsCreate
                | A::InfrastructureClientsRead,
                IdentityResource::Client { client_id: None },
            ) => true,
            (
                A::ClientsRead
                | A::ClientsUpdate
                | A::ClientsDelete
                | A::InfrastructureClientsRead
                | A::InfrastructureClientsUpdate
                | A::InfrastructureClientsDelete,
                IdentityResource::Client {
                    client_id: Some(id),
                },
            ) => !id.is_empty(),
            (
                A::ApplicationsRead | A::ApplicationsCreate,
                IdentityResource::Application { id: None },
            ) => true,
            (
                A::ApplicationsRead | A::ApplicationsUpdate | A::ApplicationsDelete,
                IdentityResource::Application { id: Some(id) },
            ) => !id.is_nil(),
            (A::UsersRead | A::UsersCreate, IdentityResource::User { id: None }) => true,
            (
                A::UsersRead
                | A::UsersUpdate
                | A::UsersDelete
                | A::UsersResetPassword
                | A::UsersMfa
                | A::UsersBlock,
                IdentityResource::User { id: Some(id) },
            ) => !id.is_nil(),
            (A::ConsentsRead, IdentityResource::Consent { user_id, id: None }) => !user_id.is_nil(),
            (
                A::ConsentsRevoke,
                IdentityResource::Consent {
                    user_id,
                    id: Some(id),
                },
            ) => !user_id.is_nil() && !id.is_nil(),
            (
                A::KeysRead | A::KeysRotate | A::KeysRevoke,
                IdentityResource::ClientKeys { client_id },
            ) => !client_id.is_empty(),
            (A::DevicesRead | A::DevicesEnroll, IdentityResource::Device { id: None }) => true,
            (
                A::DevicesRead
                | A::DevicesEnroll
                | A::DevicesRename
                | A::DevicesRevoke
                | A::DeviceRestrictionsRead
                | A::DeviceRestrictionsUpdate,
                IdentityResource::Device { id: Some(id) },
            ) => !id.is_nil(),
            (A::DevicePairingRead | A::DevicePairingUpdate, IdentityResource::DevicePairing) => {
                true
            }
            (A::IdpSecuritySync | A::KeysRotate, IdentityResource::IdpSecurity)
            | (A::ManagementSecuritySync, IdentityResource::ManagementSecurity)
            | (
                A::StorageCatalogRead | A::StorageSelectionManage,
                IdentityResource::StorageCatalog,
            ) => true,
            _ => false,
        };
        if !valid {
            return None;
        }
        match self.target {
            PermissionTarget::Application { application_id, .. }
                if self.action.application_scoped() && !application_id.is_nil() =>
            {
                Some(application_id)
            }
            PermissionTarget::Installation { .. } => Some(INSTALLATION_POLICY_ID),
            PermissionTarget::Application { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionAuditIdentity {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub service_subject: Id,
    pub service_client_id: String,
    pub actor: PermissionSubject,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionEvaluationResponse {
    pub request: PermissionEvaluationRequest,
    pub audit: PermissionAuditIdentity,
    pub allowed: bool,
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use crate::id::Id;
    use crate::idp::contract::permission_evaluation::INSTALLATION_POLICY_ID;
    use crate::idp::contract::permission_evaluation::IdentityAction;
    use crate::idp::contract::permission_evaluation::IdentityResource;
    use crate::idp::contract::permission_evaluation::PermissionEvaluationRequest;
    use crate::idp::contract::permission_evaluation::PermissionSubject;
    use crate::idp::contract::permission_evaluation::PermissionTarget;

    #[test]
    fn device_administration_requires_installation_scope_and_a_valid_device_target() {
        let device = Id::from_u128(3);
        for (action, permission, collection_allowed) in [
            (
                IdentityAction::DevicesEnroll,
                "management.devices.enroll",
                true,
            ),
            (
                IdentityAction::DevicesRename,
                "management.devices.rename",
                false,
            ),
            (
                IdentityAction::DevicesRevoke,
                "management.devices.revoke",
                false,
            ),
        ] {
            assert_eq!(action.permission(), permission);
            let mut request = PermissionEvaluationRequest {
                request_id: Id::from_u128(1),
                subject: PermissionSubject::User {
                    id: Id::from_u128(2),
                },
                action,
                target: PermissionTarget::Installation {
                    resource: IdentityResource::Device { id: Some(device) },
                },
            };
            assert_eq!(request.policy_namespace(), Some(INSTALLATION_POLICY_ID));
            for (resource, expected) in [
                (
                    IdentityResource::Device { id: None },
                    collection_allowed.then_some(INSTALLATION_POLICY_ID),
                ),
                (
                    IdentityResource::Device {
                        id: Some(Id::nil()),
                    },
                    None,
                ),
                (IdentityResource::User { id: Some(device) }, None),
            ] {
                request.target = PermissionTarget::Installation { resource };
                assert_eq!(
                    request.policy_namespace(),
                    expected,
                    "{action:?} {:?}",
                    request.target
                );
            }
            request.target = PermissionTarget::Application {
                application_id: Id::from_u128(4),
                resource: IdentityResource::Device { id: Some(device) },
            };
            assert_eq!(request.policy_namespace(), None);
        }
    }

    #[test]
    fn security_sync_permissions_are_context_exact_and_installation_scoped() {
        for (action, resource, permission) in [
            (
                IdentityAction::IdpSecuritySync,
                IdentityResource::IdpSecurity,
                "idp.security.sync",
            ),
            (
                IdentityAction::ManagementSecuritySync,
                IdentityResource::ManagementSecurity,
                "management.security.sync",
            ),
        ] {
            let mut request = PermissionEvaluationRequest {
                request_id: Id::from_u128(1),
                subject: PermissionSubject::User {
                    id: Id::from_u128(2),
                },
                action,
                target: PermissionTarget::Installation {
                    resource: resource.clone(),
                },
            };
            assert_eq!(request.policy_namespace(), Some(Id::nil()));
            assert_eq!(action.permission(), permission);
            request.target = PermissionTarget::Application {
                application_id: Id::from_u128(3),
                resource,
            };
            assert_eq!(request.policy_namespace(), None);
            request.target = PermissionTarget::Installation {
                resource: if action == IdentityAction::IdpSecuritySync {
                    IdentityResource::ManagementSecurity
                } else {
                    IdentityResource::IdpSecurity
                },
            };
            assert_eq!(request.policy_namespace(), None);
        }
    }

    #[test]
    fn user_collection_does_not_allow_updates_or_deletes() {
        let mut request = PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: Id::now_v7() },
            action: IdentityAction::UsersRead,
            target: PermissionTarget::Installation {
                resource: IdentityResource::User { id: None },
            },
        };
        assert_eq!(request.policy_namespace(), Some(Id::nil()));

        for action in [
            IdentityAction::UsersUpdate,
            IdentityAction::UsersDelete,
            IdentityAction::UsersResetPassword,
        ] {
            request.action = action;
            assert!(request.policy_namespace().is_none());
        }
    }

    #[test]
    fn user_creation_targets_only_the_installation_collection() {
        let mut request = PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: Id::now_v7() },
            action: IdentityAction::UsersCreate,
            target: PermissionTarget::Installation {
                resource: IdentityResource::User { id: None },
            },
        };
        assert_eq!(request.policy_namespace(), Some(INSTALLATION_POLICY_ID));
        request.target = PermissionTarget::Installation {
            resource: IdentityResource::User {
                id: Some(Id::now_v7()),
            },
        };
        assert_eq!(request.policy_namespace(), None);
        request.target = PermissionTarget::Application {
            application_id: Id::now_v7(),
            resource: IdentityResource::User { id: None },
        };
        assert_eq!(request.policy_namespace(), None);
    }

    #[test]
    fn client_onboarding_requires_an_installation_target() {
        let mut request = PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: Id::now_v7() },
            action: IdentityAction::ClientsRegister,
            target: PermissionTarget::Installation {
                resource: IdentityResource::Client { client_id: None },
            },
        };
        assert_eq!(request.action.permission(), "idp.clients.register");
        assert_eq!(request.policy_namespace(), Some(INSTALLATION_POLICY_ID));
        request.target = PermissionTarget::Application {
            application_id: Id::now_v7(),
            resource: IdentityResource::Client { client_id: None },
        };
        assert!(request.policy_namespace().is_none());
        request.target = PermissionTarget::Installation {
            resource: IdentityResource::Client {
                client_id: Some("caller-chosen".into()),
            },
        };
        assert!(request.policy_namespace().is_none());
    }

    #[test]
    fn client_collection_reads_allow_only_their_exact_collection_targets() {
        let application_id = Id::now_v7();
        let mut request = PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: Id::now_v7() },
            action: IdentityAction::ClientsRead,
            target: PermissionTarget::Application {
                application_id,
                resource: IdentityResource::Client { client_id: None },
            },
        };
        assert_eq!(request.policy_namespace(), Some(application_id));
        request.target = PermissionTarget::Installation {
            resource: IdentityResource::Client { client_id: None },
        };
        assert_eq!(request.policy_namespace(), Some(INSTALLATION_POLICY_ID));
        request.action = IdentityAction::InfrastructureClientsRead;
        assert_eq!(request.policy_namespace(), Some(INSTALLATION_POLICY_ID));
        request.target = PermissionTarget::Application {
            application_id,
            resource: IdentityResource::Client { client_id: None },
        };
        assert!(request.policy_namespace().is_none());

        for action in [
            IdentityAction::ClientsUpdate,
            IdentityAction::ClientsDelete,
            IdentityAction::InfrastructureClientsUpdate,
            IdentityAction::InfrastructureClientsDelete,
        ] {
            request.action = action;
            request.target = if action.application_scoped() {
                PermissionTarget::Application {
                    application_id,
                    resource: IdentityResource::Client { client_id: None },
                }
            } else {
                PermissionTarget::Installation {
                    resource: IdentityResource::Client { client_id: None },
                }
            };
            assert!(request.policy_namespace().is_none());
        }
    }

    #[test]
    fn permission_scope_cannot_escalate() {
        let mut request = PermissionEvaluationRequest {
            request_id: Id::nil(),
            subject: PermissionSubject::User { id: Id::nil() },
            action: IdentityAction::ClientsCreate,
            target: PermissionTarget::Installation {
                resource: IdentityResource::Client { client_id: None },
            },
        };
        assert_eq!(request.policy_namespace(), Some(INSTALLATION_POLICY_ID));
        request.target = PermissionTarget::Application {
            application_id: Id::nil(),
            resource: IdentityResource::Client { client_id: None },
        };
        assert!(request.policy_namespace().is_none());
        request.action = IdentityAction::UsersDelete;
        assert!(request.policy_namespace().is_none());
        request.target = PermissionTarget::Installation {
            resource: IdentityResource::User {
                id: Some(Id::from_u128(1)),
            },
        };
        assert_eq!(request.policy_namespace(), Some(Id::nil()));
        request.action = IdentityAction::DevicePairingUpdate;
        request.target = PermissionTarget::Installation {
            resource: IdentityResource::DevicePairing,
        };
        assert_eq!(request.policy_namespace(), Some(Id::nil()));
        request.target = PermissionTarget::Application {
            application_id: Id::from_u128(1),
            resource: IdentityResource::DevicePairing,
        };
        assert!(request.policy_namespace().is_none());
    }
}
