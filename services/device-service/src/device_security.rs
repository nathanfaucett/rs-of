use std::{io, sync::Arc};

use of_model::id::Id;
use ofdb_sql::Database;

use crate::{
    device_history::DeviceHistory, device_repo::DeviceRepo, ofdb::DbDeviceRepo,
    security_candidates::PeerBinding,
};

/// Device-owned Installation security capability.
///
/// The Device authority owns endpoint approval, learned revocation, and the public Device
/// projection. This port exposes only those checks and no Device persistence handle, so
/// Installation security composition cannot read Device records through it.
#[derive(Clone, Debug)]
pub struct DeviceSecurity {
    database: Arc<Database>,
    devices: DbDeviceRepo,
}

impl DeviceSecurity {
    #[must_use]
    pub fn new(database: Arc<Database>) -> Self {
        let devices = DbDeviceRepo::new(database.client());
        Self { database, devices }
    }

    /// The Device public-history adapter owned by this port.
    #[must_use]
    pub fn history(&self) -> DeviceHistory {
        DeviceHistory::new(Arc::clone(&self.database))
    }

    /// # Errors
    ///
    /// Returns permission denied when the endpoint is not an approved, admin-enabled
    /// Installation Device. A learned Device restriction or revocation denies here.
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
    async fn device_security_requires_an_approved_admin_enabled_installation_device() {
        let database = Arc::new(Database::in_memory());
        crate::ofdb::schema::up(&database)
            .await
            .expect("declare Device schema");
        let approved = DbDeviceRepo::new(database.client())
            .create(
                "approved".into(),
                "approved-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create ownerless approved Device");
        let security = DeviceSecurity::new(Arc::clone(&database));
        let binding = security
            .endpoint_binding(&approved.public_key)
            .await
            .expect("approved Installation Device binds");
        assert_eq!(binding.member, approved.id);
        security
            .peer_binding(&approved.public_key, approved.id)
            .await
            .expect("approved endpoint matches its member");

        let pending = DbDeviceRepo::new(database.client())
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
            security
                .endpoint_binding(&pending.public_key)
                .await
                .is_err(),
            "pending Device is not a trusted sync peer"
        );
        assert!(
            security
                .peer_binding(&approved.public_key, pending.id)
                .await
                .is_err(),
            "an endpoint cannot claim another member"
        );
        DbDeviceRepo::new(database.client())
            .set_admin_allowed(approved.id, false)
            .await
            .expect("restrict Device administration");
        assert!(
            security
                .endpoint_binding(&approved.public_key)
                .await
                .is_err(),
            "restricted Device is not a trusted sync peer"
        );
    }
}
