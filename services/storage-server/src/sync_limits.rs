pub fn kv_sync_config() -> ofdb_kv::SyncConfig {
    ofdb_kv::SyncConfig {
        max_frame_bytes: 1024 * 1024,
        ..Default::default()
    }
}
