#[cfg(not(feature = "std"))]
use alloc::string::String;

use chrono::{DateTime, Utc};

use crate::id::Id;

use crate::device::contract::device_info::DeviceInfo;
use crate::device::contract::device_state::DeviceState;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Device {
    pub id: Id,
    pub name: String,
    pub public_key: String,
    pub address: String,
    pub admin_allowed: bool,
    #[serde(with = "crate::device::device_state_sql")]
    pub state: DeviceState,
    #[serde(with = "chrono::serde::ts_seconds")]
    pub created_at: DateTime<Utc>,
    #[serde(with = "chrono::serde::ts_seconds")]
    pub updated_at: DateTime<Utc>,
    #[serde(with = "chrono::serde::ts_seconds_option")]
    pub revoked_at: Option<DateTime<Utc>>,
}

impl From<Device> for DeviceInfo {
    fn from(device: Device) -> Self {
        Self {
            id: device.id,
            name: device.name,
            public_key: device.public_key,
            address: device.address,
            state: device.state,
            created_at: device.created_at.timestamp(),
            updated_at: device.updated_at.timestamp(),
            revoked_at: device.revoked_at.map(|time| time.timestamp()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::device::device::Device;

    #[test]
    fn installation_device_has_configuration_without_user_owner() {
        let json = r#"{"id":"00000000-0000-0000-0000-000000000001","name":"device","public_key":"key","address":"address","admin_allowed":true,"state":1,"created_at":1,"updated_at":1,"revoked_at":null}"#;
        let device = serde_json::from_str::<Device>(json).expect("ownerless Device");
        assert!(device.admin_allowed);
        let value = serde_json::to_value(device).expect("serialize Device");
        assert!(value.get("owner_subject").is_none());
        assert_eq!(value["admin_allowed"], true);
    }
}
