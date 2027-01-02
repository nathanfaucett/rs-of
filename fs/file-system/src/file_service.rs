use std::{
    error::Error as StdError,
    fmt::{self, Debug},
    future::ready,
    io,
};

use bytes::Bytes;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use uuid::Uuid;

use ofdb_platform::{BoxFuture, MaybeSend, MaybeSync};

use crate::{Entry, Error, FileClient, FileKind};

pub const DEFAULT_SCAN_LIMIT: u32 = 256;
pub const MAX_SCAN_LIMIT: u32 = 4096;
pub const MAX_FILE_READ_LENGTH: u32 = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OpenRequest {
    pub path: String,
    pub revision: Option<Uuid>,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct FileHandleId(pub Uuid);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "PeerId: Ord + Deserialize<'de>"))]
pub struct ScanPage<PeerId> {
    pub entries: Vec<Entry<PeerId>>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FileOperation {
    Open(OpenRequest),
    Read {
        handle: FileHandleId,
        offset: u64,
        length: u32,
    },
    Write {
        handle: FileHandleId,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    },
    Scan {
        handle: FileHandleId,
        cursor: Option<String>,
        limit: u32,
    },
    Close {
        handle: FileHandleId,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "PeerId: Ord + Deserialize<'de>"))]
pub enum FileResponse<PeerId> {
    Opened {
        handle: FileHandleId,
        entry: Entry<PeerId>,
        revision: Uuid,
    },
    ReadChunk(Bytes),
    ReadEnd,
    Written {
        count: u32,
        revision: Uuid,
    },
    Page(ScanPage<PeerId>),
    Closed,
    Error(FileServiceError),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FileServiceError {
    NotFound,
    NotDirectory,
    IsDirectory,
    InvalidReadLength,
    InvalidScanLimit,
    InvalidScanCursor,
    StaleRevision,
    PassthroughWrite,
    ContentUnavailable,
    PermissionDenied,
    UnknownHandle,
    Io,
}

pub type FileFuture<'a, T> = BoxFuture<'a, T>;

/// An open file or directory that expects one Content Revision. Each write advances the
/// expected revision. A write by another client makes the handle stale.
pub struct OpenFile<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    client: FileClient<PeerId>,
    path: String,
    revision: Uuid,
    kind: FileKind,
}

impl<PeerId> Debug for OpenFile<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenFile")
            .field("path", &self.path)
            .field("revision", &self.revision)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl<PeerId> OpenFile<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    pub(crate) fn new(client: FileClient<PeerId>, entry: Entry<PeerId>) -> Self {
        Self {
            client,
            path: entry.path,
            revision: entry.meta.revision,
            kind: entry.meta.kind,
        }
    }

    /// Returns the Content Revision this handle expects for its next operation.
    #[must_use]
    pub const fn revision(&self) -> Uuid {
        self.revision
    }

    /// Changes the file length and advances this handle to the resulting Content Revision.
    ///
    /// # Errors
    ///
    /// Returns an error for stale revisions, wrong file types, Residency restrictions, or
    /// content/storage failures.
    pub async fn truncate(&mut self, length: u64) -> Result<Uuid, Error>
    where
        PeerId: MaybeSend + MaybeSync,
    {
        self.require_file()?;
        self.revision = self
            .client
            .truncate(&self.path, self.revision, length)
            .await?;
        Ok(self.revision)
    }

    /// Closes this handle.
    ///
    /// # Errors
    ///
    /// This operation currently always returns `Ok(())`.
    pub fn close(self) -> impl Future<Output = Result<(), Error>> {
        drop(self);
        ready(Ok(()))
    }

    fn require_file(&self) -> Result<(), Error> {
        if self.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        Ok(())
    }
}

pub trait FileHandle<PeerId>: MaybeSend + MaybeSync {
    type Error: StdError + 'static;

    fn read(&mut self, offset: u64, length: u32) -> FileFuture<'_, Result<Bytes, Self::Error>>;

    fn write(&mut self, offset: u64, data: Bytes) -> FileFuture<'_, Result<u32, Self::Error>>;

    fn scan(
        &mut self,
        cursor: Option<String>,
        limit: u32,
    ) -> FileFuture<'_, Result<ScanPage<PeerId>, Self::Error>>;

    fn close(self: Box<Self>) -> FileFuture<'static, Result<(), Self::Error>>;
}

impl<PeerId> FileHandle<PeerId> for OpenFile<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    type Error = Error;

    fn read(&mut self, offset: u64, length: u32) -> FileFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            self.require_file()?;
            self.client
                .read_range(&self.path, self.revision, offset, length)
                .await
        })
    }

    fn write(&mut self, offset: u64, data: Bytes) -> FileFuture<'_, Result<u32, Error>> {
        Box::pin(async move {
            self.require_file()?;
            let count = written_length(&data)?;
            self.revision = self
                .client
                .write_at(&self.path, self.revision, offset, data)
                .await?;
            Ok(count)
        })
    }

    fn scan(
        &mut self,
        cursor: Option<String>,
        limit: u32,
    ) -> FileFuture<'_, Result<ScanPage<PeerId>, Error>> {
        Box::pin(async move {
            if self.kind != FileKind::Directory {
                return Err(Error::NotDirectory);
            }
            self.client.scan(&self.path, cursor.as_deref(), limit).await
        })
    }

    fn close(self: Box<Self>) -> FileFuture<'static, Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }
}

/// The byte count that a write operation reports.
pub fn written_length(data: &Bytes) -> Result<u32, Error> {
    u32::try_from(data.len()).map_err(|_error| {
        Error::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "write is too large",
        ))
    })
}

pub fn scan_limit(limit: u32) -> Result<usize, Error> {
    let limit = if limit == 0 {
        DEFAULT_SCAN_LIMIT
    } else {
        limit
    };
    (limit <= MAX_SCAN_LIMIT)
        .then_some(limit as usize)
        .ok_or(Error::InvalidScanLimit)
}

pub fn scan_page<PeerId: Clone + Ord>(
    entries: Vec<Entry<PeerId>>,
    cursor: Option<&str>,
    limit: u32,
) -> Result<ScanPage<PeerId>, Error> {
    let limit = scan_limit(limit)?;
    let start = cursor
        .map(|cursor| {
            entries
                .iter()
                .position(|entry| entry.path == cursor)
                .map(|position| position + 1)
                .ok_or(Error::InvalidScanCursor)
        })
        .transpose()?
        .unwrap_or(0);
    let entries_len = entries.len();
    let page = entries
        .into_iter()
        .skip(start)
        .take(limit)
        .collect::<Vec<_>>();
    let next = (start + page.len() < entries_len)
        .then(|| page.last().map(|entry| entry.path.clone()))
        .flatten();
    Ok(ScanPage {
        entries: page,
        next,
    })
}
