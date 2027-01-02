use std::time::Duration;

pub const SESSION_TIMEOUT: Duration = Duration::from_secs(120);

pub fn kv_sync_config() -> ofdb_kv::SyncConfig {
    ofdb_kv::SyncConfig::default()
}

pub fn is_terminal(error: &std::io::Error) -> bool {
    is_terminal_kind(error.kind())
}

pub const fn is_terminal_kind(kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind;
    matches!(
        kind,
        ErrorKind::PermissionDenied
            | ErrorKind::InvalidData
            | ErrorKind::InvalidInput
            | ErrorKind::FileTooLarge
    )
}

pub fn filesystem_error_kind(error: &file_system::Error) -> std::io::ErrorKind {
    use file_system::Error;
    use std::io::ErrorKind;
    match error {
        Error::Io(error) => error.kind(),
        Error::PermissionDenied => ErrorKind::PermissionDenied,
        Error::SyncValidation(_) | Error::ContentIntegrity => ErrorKind::InvalidInput,
        Error::InvalidSyncFrame(_) => ErrorKind::InvalidData,
        Error::SyncFrameTooLarge
        | Error::SyncSessionTooLarge { .. }
        | Error::SyncCapacity { .. }
        | Error::ContentTooLarge => ErrorKind::FileTooLarge,
        Error::Cancelled => ErrorKind::Interrupted,
        _ => ErrorKind::Other,
    }
}

pub fn filesystem_sync_error(error: file_system::Error) -> std::io::Error {
    match error {
        file_system::Error::Io(error) => error,
        error => std::io::Error::new(filesystem_error_kind(&error), error),
    }
}
