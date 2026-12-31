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
    if let Some(first) = repo
        .create_first(name.into(), endpoint.into(), String::new())
        .await
        .expect("first fixture Device")
    {
        return first.id;
    }
    let accepting = repo
        .list_approved()
        .await
        .expect("approved fixture Devices")
        .remove(0);
    let pending = repo
        .create_pairing(
            name.into(),
            endpoint.into(),
            String::new(),
            accepting.public_key,
        )
        .await
        .expect("pending fixture Device");
    repo.approve_pairing(pending.id)
        .await
        .expect("fixture approval")
        .expect("pending fixture Device");
    pending.id
}
