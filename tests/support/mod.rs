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

pub async fn seed_approved_device(
    repo: &impl device_service::DeviceRepo,
    name: &str,
    endpoint: &str,
) -> of_model::id::Id {
    let pending = repo
        .create(name.into(), endpoint.into(), String::new(), Vec::new(), 0)
        .await
        .expect("pending fixture Device");
    if pending.state == device_service::DeviceState::Pending {
        repo.approve_by_admin(pending.id)
            .await
            .expect("fixture approval")
            .expect("pending fixture Device");
    }
    pending.id
}
