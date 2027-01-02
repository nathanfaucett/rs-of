#![allow(
    clippy::future_not_send,
    clippy::absolute_paths,
    reason = "integration scenarios exercise generated client APIs end to end"
)]
pub mod client_onboarding;
pub mod identity;
pub mod native;
pub mod owner_adapters;

pub mod timing;
