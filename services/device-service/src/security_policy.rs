use core::fmt;

#[cfg(feature = "ofdb")]
use std::io;

use idp_service::security_sync::{
    PUBLIC_IDENTITY_POLICY_TABLES, PublicSecurityTable, public_security_tables,
};
use of_model::device::contract::device_state::DeviceState;
use of_model::id::Id;
use of_model::idp::contract::permission_evaluation::IdentityAction;
use of_model::idp::contract::permission_evaluation::IdentityResource;
use ofdb_sql::{Client, SyncCandidateView, Value};
use serde::{Deserialize, Serialize};

use crate::{
    device_repo::DeviceRepo,
    ofdb::DbDeviceRepo,
    security_candidates::{self, PeerBinding},
    security_sync::{PUBLIC_DEVICE_TABLES, public_device_columns},
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityContext {
    Idp,
    Device,
}

impl SecurityContext {
    #[must_use]
    pub const fn histories(self) -> &'static [SecurityHistory] {
        match self {
            Self::Idp => &[SecurityHistory::Idp],
            Self::Device => &[SecurityHistory::IdentityPolicy, SecurityHistory::Devices],
        }
    }

    #[must_use]
    pub const fn permission(self) -> (IdentityAction, IdentityResource) {
        match self {
            Self::Idp => (
                IdentityAction::IdpSecuritySync,
                IdentityResource::IdpSecurity,
            ),
            Self::Device => (
                IdentityAction::ManagementSecuritySync,
                IdentityResource::ManagementSecurity,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecurityHistory {
    Idp,
    IdentityPolicy,
    Devices,
}

impl SecurityHistory {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idp => "idp",
            Self::IdentityPolicy => "policy-identity",
            Self::Devices => "policy-devices",
        }
    }

    #[must_use]
    pub fn tables(self) -> Vec<&'static str> {
        match self {
            Self::Idp => public_security_tables()
                .into_iter()
                .map(PublicSecurityTable::name)
                .filter(|name| {
                    !PUBLIC_IDENTITY_POLICY_TABLES
                        .iter()
                        .any(|table| table.name() == *name)
                })
                .collect(),
            Self::IdentityPolicy => PUBLIC_IDENTITY_POLICY_TABLES
                .iter()
                .map(|table| table.name())
                .collect(),
            Self::Devices => PUBLIC_DEVICE_TABLES.to_vec(),
        }
    }

    /// # Errors
    ///
    /// Returns an error when the table, column, or historical value is not public.
    pub fn validate_value(
        self,
        table: &str,
        column: &str,
        value: &Value,
        _installation: &str,
    ) -> Result<(), String> {
        match self {
            Self::Idp => {
                let public = public_security_tables()
                    .into_iter()
                    .find(|t| t.name() == table)
                    .ok_or_else(|| format!("unknown idp table: {table}"))?;
                if !public.columns().contains(&column) {
                    return Err(format!("unknown idp column: {table}.{column}"));
                }
                if !public.permits_historical_value(column, value) {
                    return Err(format!("invalid idp value: {table}.{column}"));
                }
            }
            Self::IdentityPolicy => {
                let public = public_security_tables()
                    .into_iter()
                    .find(|t| t.name() == table)
                    .ok_or_else(|| format!("unknown identity policy table: {table}"))?;
                if !public.columns().contains(&column) {
                    return Err(format!("unknown identity policy column: {table}.{column}"));
                }
                if !public.permits_historical_value(column, value) {
                    return Err(format!("invalid identity policy value: {table}.{column}"));
                }
            }
            Self::Devices => {
                if !permits_device_table(table) {
                    return Err(format!("unknown device table: {table}"));
                }
                let columns = public_device_columns(table)
                    .ok_or_else(|| format!("unknown device table columns: {table}"))?;
                if !columns.contains(&column) {
                    return Err(format!("unknown device column: {table}.{column}"));
                }
                if !security_candidates::permits_device_value(table, column, value) {
                    return Err(format!("invalid device value: {table}.{column}"));
                }
            }
        }
        Ok(())
    }

    /// # Errors
    ///
    /// Returns an error when a candidate violates the selected public security contract.
    pub fn validate_candidate(
        self,
        view: &SyncCandidateView,
        bindings: &[PeerBinding],
    ) -> Result<(), io::Error> {
        match self {
            Self::Idp | Self::IdentityPolicy => security_candidates::validate(view)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Self::Devices => security_candidates::validate_device_history(view, bindings)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        }
    }

    /// # Errors
    ///
    /// Returns an error when a security table is unavailable or has an unreviewed schema.
    pub async fn validate_schema(self, client: &Client, tables: &[&str]) -> Result<(), io::Error> {
        let public = public_security_tables();
        for table in tables {
            let expected = match self {
                Self::Idp | Self::IdentityPolicy => public
                    .iter()
                    .find(|entry| entry.name() == *table)
                    .map(|entry| entry.columns()),
                Self::Devices => public_device_columns(table),
            };
            let result = client
                .execute_sql(&format!("SELECT * FROM {table} LIMIT 0"), None)
                .await;
            if !result
                .ok()
                .and_then(|mut results| results.pop())
                .zip(expected)
                .is_some_and(|(result, columns)| {
                    result.columns.len() == columns.len()
                        && result
                            .columns
                            .iter()
                            .all(|column| columns.contains(&column.name.as_str()))
                })
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unreviewed security schema: {table}"),
                ));
            }
        }
        Ok(())
    }
}

fn permits_device_table(table: &str) -> bool {
    PUBLIC_DEVICE_TABLES.contains(&table)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IdpPolicy {
    pub installation: String,
    pub tables: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DevicePolicy {
    pub installation: String,
    pub tables: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub installation: String,
    pub id: Id,
    pub name: String,
    pub public_key: Vec<u8>,
    pub address: String,
    pub state: DeviceState,
    pub approved_at: Option<i64>,
    pub revoked_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone)]
pub struct SecuritySync<'a> {
    devices: &'a DbDeviceRepo,
}

impl fmt::Debug for SecuritySync<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecuritySync").finish_non_exhaustive()
    }
}

impl<'a> SecuritySync<'a> {
    #[must_use]
    pub const fn new(devices: &'a DbDeviceRepo) -> Self {
        Self { devices }
    }

    /// # Errors
    ///
    /// Returns permission denied when the endpoint is not an approved, admin-enabled Installation Device.
    pub async fn endpoint_binding(&self, endpoint: &str) -> Result<PeerBinding, io::Error> {
        let device = self
            .devices
            .find_approved_by_public_key(endpoint)
            .await
            .map_err(|_error| denied())?
            .ok_or_else(denied)?;
        if !device.admin_allowed {
            return Err(denied());
        }
        Ok(PeerBinding {
            member: device.id,
            endpoint: endpoint.to_owned(),
        })
    }

    /// # Errors
    ///
    /// Returns permission denied when the endpoint does not match the requested member.
    pub async fn peer_binding(&self, endpoint: &str, member: Id) -> Result<PeerBinding, io::Error> {
        let binding = self.endpoint_binding(endpoint).await?;
        if binding.member != member {
            return Err(denied());
        }
        Ok(binding)
    }
}

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "permission denied")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn security_sync_requires_an_approved_admin_enabled_installation_device() {
        let database = ofdb_sql::Database::in_memory();
        crate::ofdb::schema::up(&database)
            .await
            .expect("declare Device schema");
        let repo = DbDeviceRepo::new(database.client());
        let approved = repo
            .create(
                "approved".into(),
                "approved-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create ownerless approved Device");
        let binding = SecuritySync::new(&repo)
            .endpoint_binding(&approved.public_key)
            .await
            .expect("approved Installation Device binds");
        assert_eq!(binding.member, approved.id);

        let pending = repo
            .create(
                "pending".into(),
                "pending-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create pending Device");
        assert!(
            SecuritySync::new(&repo)
                .endpoint_binding(&pending.public_key)
                .await
                .is_err(),
            "pending Device is not a trusted sync peer"
        );
        repo.set_admin_allowed(approved.id, false)
            .await
            .expect("restrict Device administration");
        assert!(
            SecuritySync::new(&repo)
                .endpoint_binding(&approved.public_key)
                .await
                .is_err(),
            "restricted Device is not a trusted sync peer"
        );
    }
}
