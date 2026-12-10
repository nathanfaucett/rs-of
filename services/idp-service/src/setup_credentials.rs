use std::io;

use of_model::idp::contract::application_registration::ApplicationRegistration;

use of_model::idp::contract::client_profile::ClientProfile;

use of_model::idp::contract::client_registration::ClientRegistration;

use of_model::idp::contract::client_type::ClientType;

use of_model::idp::contract::grant_type::GrantType;

use of_model::idp::contract::token_endpoint_auth_method::TokenEndpointAuthMethod;

use of_model::id::Id;
use of_model::idp::contract::permission_evaluation::MANAGEMENT_APPLICATION_URI;
use of_model::storage::resource_catalog::ResourceKind;
use serde::{Deserialize, Serialize};

use crate::repo::RawKeyringRepo;

const IDP_MANAGEMENT_CLIENT_NAME: &str = "IdP to Management - Permission evaluation";
const DEVICE_MANAGEMENT_IDP_CLIENT_NAME: &str =
    "Device and Management to IdP - Token validation and User lookup";
const STORAGE_IDP_CLIENT_NAME: &str = "Storage to IdP - Token validation";
const STORAGE_DEVICE_CLIENT_NAME: &str = "Storage to Device - Approved endpoint access";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupRelationship {
    IdpManagement,
    ManagementIdp,
    StorageIdp,
    StorageManagement,
}

impl SetupRelationship {
    #[must_use]
    pub const fn owner(self) -> &'static str {
        match self {
            Self::IdpManagement => "idp",
            Self::ManagementIdp => "management",
            Self::StorageIdp | Self::StorageManagement => "storage",
        }
    }
    #[must_use]
    pub fn registration(
        self,
        id: Id,
        idp: &str,
        management: &str,
        storage: &str,
    ) -> ClientRegistration {
        let (consumer, name, scopes, audience): (&str, &str, &[&str], &str) = match self {
            Self::IdpManagement => (
                idp,
                IDP_MANAGEMENT_CLIENT_NAME,
                &["management.permission.evaluate"],
                "idp-management",
            ),
            Self::ManagementIdp => (
                management,
                DEVICE_MANAGEMENT_IDP_CLIENT_NAME,
                &["idp.token.validate", "idp.user.lookup"],
                idp,
            ),
            Self::StorageIdp => (
                storage,
                STORAGE_IDP_CLIENT_NAME,
                &["idp.token.validate"],
                idp,
            ),
            Self::StorageManagement => (
                storage,
                STORAGE_DEVICE_CLIENT_NAME,
                &["management.device.list", "management.device.lookup"],
                storage,
            ),
        };
        ClientRegistration {
            application: ApplicationRegistration {
                name: Some(
                    if self == Self::ManagementIdp {
                        "device"
                    } else {
                        self.owner()
                    }
                    .into(),
                ),
                uri: consumer.into(),
                description: None,
            },
            client_id: Some(id.to_string()),
            client_secret: None,
            client_id_issued_at: None,
            client_secret_expires_at: None,
            client_name: name.into(),
            client_uri: Some(consumer.into()),
            logo_uri: None,
            contacts: Vec::new(),
            terms_of_service_uri: None,
            policy_uri: None,
            client_type: ClientType::Confidential,
            profile: ClientProfile::Web,
            redirect_uris: Vec::new(),
            allowed_grant_types: vec![GrantType::ClientCredentials],
            response_types: Vec::new(),
            allowed_scopes: scopes.iter().map(|scope| (*scope).into()).collect(),
            allowed_audiences: match self {
                Self::ManagementIdp => vec![
                    idp.into(),
                    "idp-management".into(),
                    management.into(),
                    storage.into(),
                    "storage:databases".into(),
                    "storage:filesystems".into(),
                ],
                Self::StorageIdp => vec![
                    idp.into(),
                    MANAGEMENT_APPLICATION_URI.into(),
                    "storage:databases".into(),
                    ResourceKind::Kv
                        .storage_audience()
                        .into(),
                    "storage:filesystems".into(),
                ],
                _ => vec![audience.into()],
            },
            token_endpoint_auth_method: if self == Self::IdpManagement {
                TokenEndpointAuthMethod::ClientSecretBasic
            } else {
                TokenEndpointAuthMethod::ClientSecretPost
            },
            software_statement: None,
            software_id: None,
            software_version: None,
        }
    }
}



/// Call only after persisting an owner-local attempted-material fence for this exact slot.
///
/// # Errors
/// Returns an I/O error if secure randomness or protected storage is unavailable or inconsistent.
pub fn create_setup_secret(service: &str, slot: &str) -> io::Result<()> {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let provider = RawKeyringRepo::new(service).map_err(io::Error::other)?;
    if provider
        .load("", "", slot)
        .map_err(io::Error::other)?
        .is_some()
    {
        return Err(io::Error::other("unexpected protected setup material"));
    }
    let mut random = [0u8; 32];
    getrandom::fill(&mut random)
        .map_err(|_error| io::Error::other("secure randomness unavailable"))?;
    let mut secret = String::with_capacity(64);
    for byte in random {
        secret.push(char::from(HEX[usize::from(byte >> 4)]));
        secret.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    provider
        .store("", "", slot, secret.as_bytes())
        .map_err(io::Error::other)?;
    if load_setup_secret(service, slot)? != secret {
        return Err(io::Error::other(
            "protected setup material readback disagrees",
        ));
    }
    Ok(())
}

/// Idempotent deletion of the captured owner-local slots, including interrupted writes.
/// Provider errors are not absence; callers retain their journals until this succeeds.
///
/// # Errors
/// Returns an I/O error if slot validation or protected storage operations fail.
pub fn delete_setup_secrets(service: &str, slots: &[(String, bool)]) -> io::Result<()> {
    if !service.starts_with("independent-setup:") {
        return Err(io::Error::other(
            "reset requires an independent setup provider namespace",
        ));
    }
    let provider = RawKeyringRepo::new(service).map_err(io::Error::other)?;
    for (index, (slot, attempted)) in slots.iter().enumerate() {
        if (slot != "endpoint"
            && slot
                .parse::<Id>()
                .map_or(true, |id| id.is_nil() || id.to_string() != *slot))
            || slots[..index].iter().any(|(other, _)| other == slot)
        {
            return Err(io::Error::other("invalid or duplicate exact reset slot"));
        }
        if !attempted
            && provider
                .load("", "", slot)
                .map_err(io::Error::other)?
                .is_some()
        {
            return Err(io::Error::other(
                "unattempted slot contains protected material; evidence retained",
            ));
        }
    }
    for (slot, attempted) in slots {
        if *attempted
            && provider
                .load("", "", slot)
                .map_err(io::Error::other)?
                .is_some()
        {
            provider.delete("", "", slot).map_err(io::Error::other)?;
        }
        if provider
            .load("", "", slot)
            .map_err(io::Error::other)?
            .is_some()
        {
            return Err(io::Error::other(
                "protected reset deletion did not remove exact slot",
            ));
        }
    }
    Ok(())
}

/// # Errors
/// Returns an I/O error if protected material is unavailable or malformed.
pub fn load_setup_secret(service: &str, slot: &str) -> io::Result<String> {
    let bytes = RawKeyringRepo::new(service)
        .map_err(io::Error::other)?
        .load("", "", slot)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("attempted protected setup material is missing"))?;
    let value = String::from_utf8(bytes)
        .map_err(|_error| io::Error::other("protected setup material is malformed"))?;
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(io::Error::other("protected setup material is malformed"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::SetupRelationship;
    use of_model::id::Id;

    #[test]
    fn storage_introspection_client_is_allowed_to_inspect_kv_tokens() {
        let registration = SetupRelationship::StorageIdp.registration(
            Id::nil(),
            "https://node.test/idp",
            "https://node.test/device",
            "https://node.test/storage",
        );
        assert!(
            registration
                .allowed_audiences
                .iter()
                .any(|audience| audience == "storage:kv")
        );
    }

    #[test]
    fn storage_device_client_uses_only_current_endpoint_scopes() {
        let registration = SetupRelationship::StorageManagement.registration(
            Id::nil(),
            "https://node.test/idp",
            "https://node.test/device",
            "https://node.test/storage",
        );
        assert_eq!(
            registration.allowed_scopes,
            ["management.device.list", "management.device.lookup"]
        );
    }

    #[test]
    fn applications_use_service_names_and_base_uris() {
        for (relationship, name, uri, client_name) in [
            (
                SetupRelationship::IdpManagement,
                "idp",
                "https://node.test/idp",
                "IdP to Management - Permission evaluation",
            ),
            (
                SetupRelationship::ManagementIdp,
                "device",
                "https://node.test/device",
                "Device and Management to IdP - Token validation and User lookup",
            ),
            (
                SetupRelationship::StorageIdp,
                "storage",
                "https://node.test/storage",
                "Storage to IdP - Token validation",
            ),
            (
                SetupRelationship::StorageManagement,
                "storage",
                "https://node.test/storage",
                "Storage to Device - Approved endpoint access",
            ),
        ] {
            let registration = relationship.registration(
                Id::nil(),
                "https://node.test/idp",
                "https://node.test/device",
                "https://node.test/storage",
            );
            assert_eq!(registration.application.name.as_deref(), Some(name));
            assert_eq!(registration.application.uri, uri);
            assert_eq!(registration.client_uri.as_deref(), Some(uri));
            assert_eq!(registration.client_name, client_name);
        }
    }
}