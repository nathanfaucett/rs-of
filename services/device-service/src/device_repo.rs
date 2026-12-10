#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

use of_model::device::contract::device_pairing::DevicePairingRequest;
use of_model::device::contract::trusted_device::TrustedDevice;
use of_model::device::device::Device;
use of_model::id::Id;

use of_model::device_error::DeviceResult;

pub trait DeviceRepo {
    fn create(
        &self,
        name: String,
        public_key: String,
        address: String,
        enrollment_code_hash: Vec<u8>,
        enrollment_expires_at: i64,
    ) -> impl Future<Output = DeviceResult<Device>>;

    fn create_pairing(
        &self,
        name: String,
        public_key: String,
        address: String,
        accepting_public_key: String,
    ) -> impl Future<Output = DeviceResult<Device>>;

    fn request_pairing_once(
        &self,
        requester: String,
        request: DevicePairingRequest,
    ) -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn pending_pairing(
        &self,
        device_id: Id,
    ) -> impl Future<Output = DeviceResult<Option<(Device, String)>>>;

    fn approve_pairing(&self, device_id: Id) -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn has_any(&self) -> impl Future<Output = DeviceResult<bool>>;

    fn list(&self) -> impl Future<Output = DeviceResult<Vec<Device>>>;

    fn get(&self, device_id: Id) -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn set_admin_allowed(
        &self,
        device_id: Id,
        allowed: bool,
    ) -> impl Future<Output = DeviceResult<bool>>;

    fn list_pending(&self) -> impl Future<Output = DeviceResult<Vec<Device>>>;

    fn find_approved_by_public_key(
        &self,
        public_key: &str,
    ) -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn list_approved(&self) -> impl Future<Output = DeviceResult<Vec<TrustedDevice>>>;

    fn are_approved(
        &self,
        local_public_key: &str,
        remote_public_key: &str,
    ) -> impl Future<Output = DeviceResult<bool>>;

    fn approve(
        &self,
        device_id: Id,
        enrollment_code_hash: &[u8],
    ) -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn approve_by_admin(&self, device_id: Id)
    -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn rename(
        &self,
        device_id: Id,
        name: String,
    ) -> impl Future<Output = DeviceResult<Option<Device>>>;

    fn revoke(
        &self,
        device_id: Id,
        protected_public_key: &str,
    ) -> impl Future<Output = DeviceResult<bool>>;

    fn revoke_self(&self, public_key: &str) -> impl Future<Output = DeviceResult<bool>>;
}
