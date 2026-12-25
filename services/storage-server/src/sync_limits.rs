use std::time::Duration;

pub const SESSION_TIMEOUT: Duration = Duration::from_secs(120);

pub fn kv_sync_config() -> ofdb_kv::SyncConfig {
    ofdb_kv::SyncConfig {
        max_frame_bytes: 1024 * 1024,
        ..Default::default()
    }
}
