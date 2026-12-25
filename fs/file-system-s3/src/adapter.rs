use std::{fmt, io, time::Duration};

use bytes::Bytes;
use file_system::{ContentAdapter, ContentRevision, Error, FileFuture};
use futures_util::TryStreamExt;
use object_store::aws::AmazonS3;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, PutMode, PutOptions};
use tokio::time::timeout;

/// S3 content for one filesystem scope in a provisioned bucket.
pub struct S3ContentAdapter {
    store: AmazonS3,
    prefix: Path,
    max_bytes: usize,
    deadline: Duration,
}

impl fmt::Debug for S3ContentAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3ContentAdapter").finish_non_exhaustive()
    }
}

impl S3ContentAdapter {
    /// Uses a dedicated, stable bucket prefix shared by replicas of this File System.
    /// The deadline covers the entire provider operation, including retries and response bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if the prefix is empty or invalid.
    pub fn new(
        store: AmazonS3,
        prefix: &str,
        max_bytes: usize,
        deadline: Duration,
    ) -> Result<Self, Error> {
        let prefix = Path::parse(prefix).map_err(|_invalid| Error::InvalidPath)?;
        if prefix.as_ref().is_empty() {
            return Err(Error::InvalidPath);
        }
        Ok(Self {
            store,
            prefix,
            max_bytes,
            deadline,
        })
    }

    fn key(&self, revision: ContentRevision) -> Path {
        self.prefix
            .clone()
            .join(revision.file_id.to_string())
            .join(revision.revision.to_string())
    }

    async fn download(&self, key: &Path, max_bytes: usize) -> Result<Bytes, Error> {
        let response = self
            .store
            .get(key)
            .await
            .map_err(|error| provider_error(&error))?;
        let size =
            usize::try_from(response.meta.size).map_err(|_overflow| Error::ContentTooLarge)?;
        if size > max_bytes {
            return Err(Error::ContentTooLarge);
        }

        let mut stream = response.into_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = stream
            .try_next()
            .await
            .map_err(|error| provider_error(&error))?
        {
            if chunk.len() > max_bytes - bytes.len() {
                return Err(Error::ContentTooLarge);
            }
            if chunk.len() > size - bytes.len() {
                return Err(Error::ContentUnavailable);
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.len() != size {
            return Err(Error::ContentUnavailable);
        }
        Ok(Bytes::from(bytes))
    }
}

impl ContentAdapter for S3ContentAdapter {
    fn publish(
        &self,
        revision: ContentRevision,
        bytes: Bytes,
    ) -> FileFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            if bytes.len() > self.max_bytes {
                return Err(Error::ContentTooLarge);
            }
            let key = self.key(revision);
            timeout(self.deadline, async {
                let options = PutOptions {
                    mode: PutMode::Create,
                    ..PutOptions::default()
                };
                match self
                    .store
                    .put_opts(&key, bytes.clone().into(), options)
                    .await
                {
                    Ok(_) => Ok(()),
                    Err(object_store::Error::AlreadyExists { .. }) => {
                        match self.download(&key, bytes.len()).await {
                            Ok(existing) if existing == bytes => Ok(()),
                            Ok(_) | Err(Error::ContentTooLarge) => Err(Error::ContentIntegrity),
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(provider_error(&error)),
                }
            })
            .await
            .map_err(|_elapsed| deadline_error())?
        })
    }

    fn fetch(
        &self,
        revision: ContentRevision,
        max_bytes: usize,
    ) -> FileFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            timeout(
                self.deadline,
                self.download(&self.key(revision), max_bytes.min(self.max_bytes)),
            )
            .await
            .map_err(|_elapsed| deadline_error())?
        })
    }
}

// Provider errors can include private endpoints, keys, or request details.
const fn provider_error(error: &object_store::Error) -> Error {
    match error {
        object_store::Error::PermissionDenied { .. }
        | object_store::Error::Unauthenticated { .. } => Error::PermissionDenied,
        _ => Error::ContentUnavailable,
    }
}

fn deadline_error() -> Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        "S3 content transfer deadline exceeded",
    )
    .into()
}
