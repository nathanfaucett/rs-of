#![allow(
    clippy::redundant_pub_crate,
    reason = "public API for route composition"
)]
pub(crate) mod device;
pub(crate) mod device_restriction;

pub(crate) mod device_self_revocation;
pub(crate) mod devices;
pub(crate) mod health;

pub(crate) mod version;

#[cfg(test)]
pub mod device_authority_tests;

#[cfg(test)]
pub mod permission_boundary_tests;
