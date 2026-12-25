use std::fmt::Debug;

use bytes::Bytes;
use futures_util::stream;
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Entry, Error, FileFuture, FileSystem, MAX_FILE_READ_LENGTH, OperationControl, RemoteOperation,
    Residency,
};

/// The immutable address and expected digest of one complete file revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContentRevision {
    pub file_id: Uuid,
    pub revision: Uuid,
    pub digest: [u8; 32],
}

impl ContentRevision {
    fn from_entry<PeerId>(entry: &Entry<PeerId>, expected_revision: Uuid) -> Result<Self, Error> {
        if entry.meta.revision != expected_revision {
            return Err(Error::StaleRevision);
        }
        Ok(Self {
            file_id: entry.meta.file_id,
            revision: entry.meta.revision,
            digest: entry.meta.content_digest.ok_or(Error::IsDirectory)?,
        })
    }

    const fn operation(self) -> RemoteOperation {
        RemoteOperation::PublishContent {
            file_id: self.file_id,
            revision: self.revision,
        }
    }
}

/// Publishes and fetches complete revisions for one caller-selected File System.
/// The adapter owns routing, credentials, and transport deadlines.
pub trait ContentAdapter: MaybeSend + MaybeSync {
    /// Stores verified bytes at the immutable revision address. A retry with the same
    /// revision and bytes must be safe after interruption or loss of the response.
    fn publish(&self, revision: ContentRevision, bytes: Bytes)
    -> FileFuture<'_, Result<(), Error>>;

    /// Returns the complete revision. Enforce `max_bytes` before buffering provider data.
    fn fetch(
        &self,
        revision: ContentRevision,
        max_bytes: usize,
    ) -> FileFuture<'_, Result<Bytes, Error>>;
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    /// Publishes verified local bytes from a Full path. This does not change local metadata
    /// or Residency. A failed provider response can leave the remote outcome unknown.
    ///
    /// # Errors
    ///
    /// Returns an error for a stale revision, missing or corrupt content, insufficient
    /// Residency, exceeded size limit, denied operation, or adapter failure.
    pub async fn publish_content(
        &self,
        path: &str,
        revision: Uuid,
        adapter: &dyn ContentAdapter,
        max_bytes: usize,
        control: &OperationControl<PeerId>,
        peer: PeerId,
    ) -> Result<(), Error> {
        let (address, bytes) = self
            .owner
            .wait(control.wait(async {
                let access = self.access().await?;
                let address = ContentRevision::from_entry(&access.entry(path).await?, revision)?;
                if access.residency(path)? != Residency::Full {
                    return Err(Error::PermissionDenied);
                }
                let mut bytes = Vec::new();
                loop {
                    let remaining = max_bytes - bytes.len();
                    let length = u32::try_from(remaining.saturating_add(1))
                        .unwrap_or(MAX_FILE_READ_LENGTH)
                        .min(MAX_FILE_READ_LENGTH);
                    let chunk = access
                        .read_range(path, revision, bytes.len() as u64, length)
                        .await?;
                    if chunk.is_empty() {
                        break;
                    }
                    if chunk.len() > remaining {
                        return Err(Error::ContentTooLarge);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                drop(access);
                let digest: [u8; 32] = Sha256::digest(&bytes).into();
                if digest != address.digest {
                    return Err(Error::ContentIntegrity);
                }
                Ok((address, Bytes::from(bytes)))
            }))
            .await???;
        self.owner
            .wait(control.admit(peer, address.operation()))
            .await??;
        self.owner
            .wait(control.wait(adapter.publish(address, bytes)))
            .await??
    }

    /// Fetches and verifies the exact current revision before retaining its bytes locally.
    /// Like a peer fetch, this can cache bytes in Passthrough Residency. It does not
    /// change the Residency rule or publish metadata.
    ///
    /// # Errors
    ///
    /// Returns an error for a stale revision, exceeded size limit, digest mismatch,
    /// denied operation, or adapter or local storage failure.
    pub async fn fetch_content(
        &self,
        path: &str,
        revision: Uuid,
        adapter: &dyn ContentAdapter,
        max_bytes: usize,
        control: &OperationControl<PeerId>,
        peer: PeerId,
    ) -> Result<(), Error> {
        let entry = self.owner.wait(control.wait(self.entry(path))).await???;
        let address = ContentRevision::from_entry(&entry, revision)?;
        self.owner
            .wait(control.admit(peer.clone(), address.operation()))
            .await??;
        let bytes = self
            .owner
            .wait(control.wait(adapter.fetch(address, max_bytes)))
            .await???;
        if bytes.len() > max_bytes {
            return Err(Error::ContentTooLarge);
        }
        self.store_content(&entry, stream::iter([Ok(bytes)]), control, peer)
            .await
    }
}
