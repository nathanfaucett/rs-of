#![allow(
    clippy::absolute_paths,
    clippy::large_futures,
    reason = "system test drives whole service run futures and client paths"
)]
#![cfg(target_os = "linux")]

#[path = "system/create.rs"]
mod create;

#[tokio::test]
#[ignore = "requires built service launcher and identity-database; see tests/system/README.md"]
async fn independent_create_and_use() {
    create::scenario().await;
}

#[tokio::test]
#[ignore = "requires built service launcher and identity-database; see tests/system/README.md"]
async fn independent_retained_restart() {
    create::restart_scenario().await;
}

#[tokio::test]
#[ignore = "requires built service launcher; see tests/system/README.md"]
async fn independent_local_owner_create_and_restart() {
    create::local_restart_scenario().await;
}

#[tokio::test]
#[ignore = "requires built service launcher; see tests/system/README.md"]
async fn independent_permission_resource_denial() {
    create::denial_scenario().await;
}

#[tokio::test]
#[ignore = "requires built service launcher; see tests/system/README.md"]
async fn independent_shared_device_selection_blocker() {
    create::shared_device_selection_blocker_scenario().await;
}

#[tokio::test]
#[ignore = "requires built service launcher; see tests/system/README.md"]
async fn independent_shared_sql_member_access() {
    create::shared_sql_scenario().await;
}
