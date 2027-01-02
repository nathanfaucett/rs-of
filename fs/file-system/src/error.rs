use std::{error::Error as StdError, fmt, io};

/// A stable category for an [`Error`]. Match on it instead of the message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    /// The request or the received data is invalid.
    Validation,
    /// The current state does not permit the operation.
    Rejected,
    /// Policy or authorization does not permit the operation.
    Denied,
    /// This File System does not support the operation.
    Unsupported,
    LimitExceeded,
    Storage,
    /// A remote deadline expired. The outcome of a mutation is unknown.
    Timeout,
    Connect,
    Protocol,
}

impl ErrorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Validation => "validation",
            Self::Rejected => "rejected",
            Self::Denied => "denied",
            Self::Unsupported => "unsupported",
            Self::LimitExceeded => "limit-exceeded",
            Self::Storage => "storage",
            Self::Timeout => "timeout",
            Self::Connect => "connect",
            Self::Protocol => "protocol",
        }
    }
}

#[derive(Debug)]
pub enum Error {
    /// The File System handle was closed.
    Closed,
    /// A remote call passed its deadline. The outcome of a mutation is unknown.
    Timeout,
    Unsupported(&'static str),
    InvalidPath,
    InvalidResourceId,
    NotFound,
    NotDirectory,
    IsDirectory,
    DirectoryNotEmpty,
    TypeConflict,
    AlreadyExists,
    InvalidChunkSize,
    InvalidReadLength,
    InvalidScanLimit,
    InvalidScanCursor,
    StaleRevision,
    ContentUnavailable,
    ContentIntegrity,
    ContentTooLarge,
    PassthroughWrite,
    Offline,
    PermissionDenied,
    Cancelled,
    NoPeers,
    NoReachableProvider,
    SyncFrameTooLarge,
    SyncCapacity {
        item: &'static str,
        max: usize,
    },
    SyncValidation(String),
    SyncSessionTooLarge {
        size: usize,
        max: usize,
    },
    InvalidSyncFrame(String),
    Io(io::Error),
    Metadata(String),
}

impl Error {
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidPath
            | Self::InvalidResourceId
            | Self::InvalidChunkSize
            | Self::InvalidScanCursor
            | Self::ContentIntegrity
            | Self::SyncValidation(_) => ErrorKind::Validation,
            Self::Closed
            | Self::NotFound
            | Self::NotDirectory
            | Self::IsDirectory
            | Self::DirectoryNotEmpty
            | Self::TypeConflict
            | Self::AlreadyExists
            | Self::StaleRevision => ErrorKind::Rejected,
            Self::PermissionDenied => ErrorKind::Denied,
            Self::PassthroughWrite | Self::Unsupported(_) => ErrorKind::Unsupported,
            Self::InvalidReadLength
            | Self::InvalidScanLimit
            | Self::SyncSessionTooLarge { .. }
            | Self::SyncFrameTooLarge
            | Self::SyncCapacity { .. }
            | Self::ContentTooLarge => ErrorKind::LimitExceeded,
            Self::Timeout => ErrorKind::Timeout,
            Self::Offline | Self::Cancelled | Self::NoPeers | Self::NoReachableProvider => {
                ErrorKind::Connect
            }
            Self::InvalidSyncFrame(_) => ErrorKind::Protocol,
            Self::ContentUnavailable | Self::Io(_) | Self::Metadata(_) => ErrorKind::Storage,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("filesystem is closed"),
            Self::Timeout => {
                f.write_str("remote filesystem deadline expired; the outcome is unknown")
            }
            Self::Unsupported(reason) => f.write_str(reason),
            Self::InvalidPath => {
                f.write_str("path must be relative and cannot use reserved components")
            }
            Self::InvalidResourceId => f.write_str("filesystem ID must be a UUIDv7"),
            Self::NotFound => f.write_str("path was not found"),
            Self::NotDirectory => f.write_str("path is not a directory"),
            Self::IsDirectory => f.write_str("path names a directory"),
            Self::DirectoryNotEmpty => f.write_str("directory is not empty"),
            Self::TypeConflict => f.write_str("path conflicts with an existing entry type"),
            Self::AlreadyExists => f.write_str("destination already exists"),
            Self::InvalidChunkSize => f.write_str("chunk size must not be zero"),
            Self::InvalidReadLength => f.write_str("read length is too large"),
            Self::InvalidScanLimit => f.write_str("scan limit is too large"),
            Self::InvalidScanCursor => f.write_str("scan cursor is invalid"),
            Self::StaleRevision => f.write_str("file handle revision is stale"),
            Self::ContentTooLarge => f.write_str("content exceeds the size limit"),
            Self::ContentIntegrity => f.write_str("content digest mismatch"),
            Self::ContentUnavailable => f.write_str("content is unavailable"),
            Self::PassthroughWrite => f.write_str("writes require full residency"),
            Self::Offline => f.write_str("storage is offline"),
            Self::PermissionDenied => f.write_str("operation denied by local policy"),
            Self::Cancelled => f.write_str("sync execution cancelled"),
            Self::NoPeers => f.write_str("no peers are online"),
            Self::NoReachableProvider => {
                f.write_str("no reachable provider advertises the content")
            }
            Self::SyncCapacity { item, max: 0 } => write!(f, "filesystem sync {item} exceeded"),
            Self::SyncCapacity { item, max } => write!(f, "filesystem sync {item} exceeds {max}"),
            Self::SyncValidation(reason) => {
                write!(f, "filesystem sync validation failed: {reason}")
            }
            Self::SyncFrameTooLarge => f.write_str("filesystem sync frame exceeds size limit"),
            Self::SyncSessionTooLarge { size, max } => {
                write!(f, "filesystem sync session size {size} exceeds {max} bytes")
            }
            Self::InvalidSyncFrame(error) => {
                write!(f, "invalid filesystem sync frame: {error}")
            }
            Self::Io(error) => error.fmt(f),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// A failed synchronization session. Batches that committed before the failure stay
/// committed, and a later session continues from them.
#[derive(Debug)]
pub struct SyncError(Error);

impl SyncError {
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        self.0.kind()
    }

    /// Whether a new session can succeed without a change of data, limits, or access.
    /// A terminal failure occurs again on every retry.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        match self.kind() {
            ErrorKind::Rejected => !matches!(self.0, Error::Closed),
            ErrorKind::Storage | ErrorKind::Timeout | ErrorKind::Connect => true,
            ErrorKind::Validation
            | ErrorKind::Denied
            | ErrorKind::Unsupported
            | ErrorKind::LimitExceeded
            | ErrorKind::Protocol => false,
        }
    }

    #[must_use]
    pub const fn cause(&self) -> &Error {
        &self.0
    }

    #[must_use]
    pub fn into_cause(self) -> Error {
        self.0
    }
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl StdError for SyncError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.0.source()
    }
}

impl From<Error> for SyncError {
    fn from(error: Error) -> Self {
        Self(error)
    }
}
