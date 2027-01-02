#[path = "ordered.rs"]
pub mod ordered;

use std::{
    collections::BTreeMap,
    fmt::{self, Debug},
    io,
    sync::Arc,
};

use futures_util::{StreamExt as _, stream::try_unfold};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{broadcast, mpsc::error::TrySendError};
use uuid::Uuid;

use ofdb_platform::{MaybeSend, MaybeSync};

use crate::{
    Entry, Error, FileHandle, FileHandleId, FileKind, FileOperation, FileResponse,
    FileServiceError, FileSessionService, FileSystem, MAX_FILE_READ_LENGTH, OpenRequest,
    OperationControl, RemoteOperation, Residency, SessionRequest, SyncError,
    file_service::written_length,
};

/// A path that a peer opened, bound to one Content Revision.
struct SessionFile {
    path: String,
    revision: Uuid,
}

/// Serves and fetches file content for the peers of one transport.
pub struct FileSessions<PeerId, T>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
    T: FileSessionService<PeerId> + MaybeSync + Clone + MaybeSend + 'static,
{
    file_system: FileSystem<PeerId>,
    transport: T,
    sessions: broadcast::Receiver<SessionRequest<PeerId>>,
    handles: BTreeMap<(PeerId, FileHandleId), SessionFile>,
    control: OperationControl<PeerId>,
}

impl<PeerId, T> fmt::Debug for FileSessions<PeerId, T>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
    T: FileSessionService<PeerId> + MaybeSync + Clone + MaybeSend + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSessions")
            .field("handles", &self.handles.len())
            .finish_non_exhaustive()
    }
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    /// Creates a file session executor with a caller-supplied operation policy.
    pub fn file_sessions<T>(
        &self,
        transport: T,
        control: OperationControl<PeerId>,
    ) -> FileSessions<PeerId, T>
    where
        T: FileSessionService<PeerId> + MaybeSync + Clone + MaybeSend + 'static,
    {
        let sessions = transport.subscribe_file_sessions();
        FileSessions {
            file_system: self.clone(),
            transport,
            sessions,
            handles: BTreeMap::new(),
            control: self.sync_control(control),
        }
    }
}

impl<PeerId, T> FileSessions<PeerId, T>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
    T: FileSessionService<PeerId> + MaybeSync + Clone + MaybeSend + 'static,
{
    async fn wait<F: Future>(&self, future: F) -> Result<F::Output, Error> {
        self.file_system
            .sync_replica()?
            .owner
            .wait(self.control.wait(future))
            .await?
    }

    async fn admit(&self, peer: PeerId, operation: RemoteOperation) -> Result<(), Error> {
        self.file_system
            .sync_replica()?
            .owner
            .wait(self.control.admit(peer, operation))
            .await?
    }

    /// Fetches one file revision from a reachable provider when absent locally.
    ///
    /// # Errors
    ///
    /// Returns an error for missing content/providers, admission, transport, or storage failures.
    pub async fn fetch(&self, path: &str) -> Result<(), SyncError> {
        Ok(self.fetch_revision(path, None).await?)
    }

    async fn fetch_revision(&self, path: &str, peer: Option<PeerId>) -> Result<(), Error> {
        let replica = self.file_system.sync_replica()?;
        let (entry, has_content) = self
            .wait(async { replica.access().await?.content_entry(path).await })
            .await??;
        if has_content {
            return Ok(());
        }
        let provider = match peer {
            Some(peer) => peer,
            None => self.provider(&entry.meta)?,
        };
        self.fetch_entry(&entry, provider).await
    }

    async fn fetch_entry(&self, entry: &Entry<PeerId>, provider: PeerId) -> Result<(), Error> {
        let revision = entry.meta.revision;
        let admission = RemoteOperation::PublishContent {
            file_id: entry.meta.file_id,
            revision,
        };
        self.admit(provider.clone(), admission.clone()).await?;
        let handle = self
            .wait(self.transport.open(
                provider.clone(),
                OpenRequest {
                    path: entry.path.clone(),
                    revision: Some(revision),
                },
            ))
            .await?
            .map_err(|_error| Error::Offline)?;
        let provider_ref = &provider;
        let admission = &admission;
        let content = try_unfold((handle, 0_u64), move |(mut handle, offset)| async move {
            self.admit(provider_ref.clone(), admission.clone()).await?;
            let bytes = handle
                .read(offset, MAX_FILE_READ_LENGTH)
                .await
                .map_err(|_error| Error::Offline)?;
            self.admit(provider_ref.clone(), admission.clone()).await?;
            if bytes.is_empty() {
                Box::new(handle)
                    .close()
                    .await
                    .map_err(|_error| Error::Offline)?;
                return Ok(None);
            }
            let next_offset = offset.checked_add(bytes.len() as u64).ok_or_else(|| {
                Error::Io(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "file offset overflow during sync",
                ))
            })?;
            Ok(Some((bytes, (handle, next_offset))))
        });
        // Erase the stream type so native callers can prove the fetch future is Send.
        #[cfg(not(target_arch = "wasm32"))]
        let content = content.boxed();
        #[cfg(target_arch = "wasm32")]
        let content = content.boxed_local();
        self.file_system
            .sync_replica()?
            .store_content(entry, content, &self.control, provider.clone())
            .await
    }

    /// Materializes missing current content before setting a Full Residency rule.
    /// For directories, this includes all descendant files.
    ///
    /// # Errors
    ///
    /// Returns an error for fetch, admission, or storage failures.
    pub async fn set_residency(&self, path: &str, residency: Residency) -> Result<(), SyncError> {
        let replica = self.file_system.sync_replica()?;
        if residency == Residency::Passthrough {
            return Ok(self.wait(replica.set_residency(path, residency)).await??);
        }
        let entries = self.materialize(path, false).await?;
        // Recheck under the execution lock: transfers must not hold it across network I/O.
        Ok(self
            .wait(async {
                replica
                    .access()
                    .await?
                    .set_residency_checked(path, residency, Some(&entries), || Ok(()))
                    .await
            })
            .await??)
    }

    /// Fetches missing current revisions from authorized peers, preferring listed providers.
    /// Content that no peer can serve does not stop the remaining files.
    ///
    /// # Errors
    ///
    /// Returns an error if a revision changes, no peer can serve a file, or storage fails.
    pub async fn materialize_content(&self, path: &str) -> Result<(), SyncError> {
        self.materialize(path, true).await?;
        Ok(())
    }

    async fn materialize(
        &self,
        path: &str,
        allow_unlisted_peers: bool,
    ) -> Result<Vec<Entry<PeerId>>, Error> {
        let replica = self.file_system.sync_replica()?;
        let entries = self
            .wait(async { replica.access().await?.promotion_entries(path).await })
            .await??;
        let mut failure = None;
        for entry in &entries {
            if entry.meta.kind == FileKind::File
                && !self
                    .wait(async { replica.access().await?.has_entry_content(entry).await })
                    .await??
            {
                if !allow_unlisted_peers {
                    self.fetch_entry(entry, self.provider(&entry.meta)?).await?;
                    continue;
                }
                let mut peers = self.transport.peers();
                peers.sort_by_key(|peer| !entry.meta.providers.contains(peer));
                let mut result = Err(Error::NoReachableProvider);
                for peer in peers {
                    match self.fetch_entry(entry, peer).await {
                        Ok(()) => {
                            result = Ok(());
                            break;
                        }
                        Err(error @ (Error::Cancelled | Error::StaleRevision)) => {
                            return Err(error);
                        }
                        Err(error) => result = Err(error),
                    }
                }
                if let Err(error) = result {
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(entries), Err)
    }

    /// Runs synchronization until cancellation or channel closure.
    ///
    /// # Errors
    ///
    /// Returns an error for cancellation, retirement, storage, admission, or transport failures.
    pub async fn run(mut self) -> Result<(), SyncError> {
        let owner = Arc::downgrade(&self.file_system.sync_replica()?.owner);
        // An idle session must not keep a closed root open.
        let retired = async {
            let retirement = owner.upgrade().map(|owner| owner.subscribe_retirement());
            if let Some(mut retirement) = retirement {
                let _ = retirement.wait_for(|retired| *retired).await;
            }
        };
        tokio::pin!(retired);
        loop {
            tokio::select! {
                biased;
                () = self.file_system.closed() => return Err(Error::Closed.into()),
                () = self.control.cancelled() => return Err(Error::Cancelled.into()),
                () = &mut retired => return Err(Error::PermissionDenied.into()),
                result = self.sessions.recv() => match result {
                    Ok((peer, operation, response)) => self.receive_session(peer, operation, response).await?,
                    Err(broadcast::error::RecvError::Lagged(_)) => {},
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                },
            }
        }
    }

    /// Processes currently pending synchronization work.
    ///
    /// # Errors
    ///
    /// Returns an error for cancellation, retirement, storage, admission, or transport failures.
    pub async fn pump(&mut self) -> Result<(), SyncError> {
        let result = self.pump_inner().await;
        if self.stopped().is_err() {
            self.handles.clear();
            while self.sessions.try_recv().is_ok() {}
        }
        Ok(result?)
    }

    fn stopped(&self) -> Result<(), Error> {
        self.file_system.sync_replica()?.owner.check()?;
        if self.control.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    async fn pump_inner(&mut self) -> Result<(), Error> {
        if let Err(error) = self.stopped() {
            self.handles.clear();
            while self.sessions.try_recv().is_ok() {}
            return Err(error);
        }
        while let Ok((peer, operation, response)) = self.sessions.try_recv() {
            self.receive_session(peer, operation, response).await?;
        }
        Ok(())
    }

    fn provider(&self, meta: &crate::FileMeta<PeerId>) -> Result<PeerId, Error> {
        let peers = self.transport.peers();
        if peers.is_empty() {
            return Err(Error::NoPeers);
        }
        meta.providers
            .iter()
            .find(|provider| peers.contains(provider))
            .cloned()
            .ok_or(Error::NoReachableProvider)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "session admission, execution, and response share one cancellation boundary"
    )]
    async fn receive_session(
        &mut self,
        peer: PeerId,
        operation: FileOperation,
        response: crate::SessionResponse<PeerId>,
    ) -> Result<(), Error> {
        let result: Result<Vec<FileResponse<PeerId>>, Error> = async {
            let replica = self.file_system.sync_replica()?;
            let execution = self.wait(replica.owner.execution.lock()).await?;
            let path = match &operation {
                FileOperation::Open(request) => Some(request.path.clone()),
                FileOperation::Read { handle, .. }
                | FileOperation::Write { handle, .. }
                | FileOperation::Scan { handle, .. }
                | FileOperation::Close { handle } => self
                    .handles
                    .get(&(peer.clone(), handle.clone()))
                    .map(|state| state.path.clone()),
            };
            self.admit(
                peer.clone(),
                RemoteOperation::Session {
                    operation: operation.clone(),
                    path,
                },
            )
            .await?;
            let access = replica.access().await?;
            let _execution = if matches!(operation, FileOperation::Write { .. }) {
                Some(execution)
            } else {
                drop(execution);
                None
            };
            match operation {
                FileOperation::Open(request) => {
                    let entry = access.entry(&request.path).await?;
                    let revision = entry.meta.revision;
                    if request
                        .revision
                        .is_some_and(|expected| expected != revision)
                    {
                        Err(Error::StaleRevision)
                    } else {
                        let id = self.transport.allocate_handle(&peer, &request);
                        self.handles.insert(
                            (peer.clone(), id.clone()),
                            SessionFile {
                                path: request.path,
                                revision,
                            },
                        );
                        Ok(vec![FileResponse::Opened {
                            handle: id,
                            entry,
                            revision,
                        }])
                    }
                }
                FileOperation::Read {
                    handle,
                    offset,
                    length,
                } => {
                    if length > MAX_FILE_READ_LENGTH {
                        return Err(Error::InvalidReadLength);
                    }
                    let handle = self
                        .handles
                        .get(&(peer.clone(), handle))
                        .ok_or(Error::NotFound)?;
                    let bytes = access
                        .read_range(&handle.path, handle.revision, offset, length)
                        .await?;
                    Ok(vec![FileResponse::ReadChunk(bytes), FileResponse::ReadEnd])
                }
                FileOperation::Write {
                    handle,
                    expected_revision,
                    offset,
                    data,
                } => {
                    let state = self
                        .handles
                        .get_mut(&(peer.clone(), handle))
                        .ok_or(Error::NotFound)?;
                    if state.revision == expected_revision {
                        let count = written_length(&data)?;
                        state.revision = access
                            .write_at_inner(&state.path, expected_revision, offset, data)
                            .await?;
                        Ok(vec![FileResponse::Written {
                            count,
                            revision: state.revision,
                        }])
                    } else {
                        Err(Error::StaleRevision)
                    }
                }
                FileOperation::Scan {
                    handle,
                    cursor,
                    limit,
                } => {
                    let state = self
                        .handles
                        .get_mut(&(peer.clone(), handle))
                        .ok_or(Error::NotFound)?;
                    Ok(vec![FileResponse::Page(
                        access.scan(&state.path, cursor.as_deref(), limit).await?,
                    )])
                }
                FileOperation::Close { handle } => {
                    self.handles
                        .remove(&(peer, handle))
                        .ok_or(Error::NotFound)?;
                    Ok(vec![FileResponse::Closed])
                }
            }
        }
        .await;
        if self.stopped().is_err() {
            self.handles.clear();
        }
        let responses = result
            .map_err(|error| service_error(&error))
            .unwrap_or_else(|error| vec![FileResponse::Error(error)]);
        for item in responses {
            if let Err(TrySendError::Full(item)) = response.try_send(item) {
                let _ = self.wait(response.send(item)).await;
            }
        }
        if self.stopped().is_err() {
            self.handles.clear();
        }
        Ok(())
    }
}

const fn service_error(error: &Error) -> FileServiceError {
    match error {
        Error::NotFound => FileServiceError::NotFound,
        Error::NotDirectory => FileServiceError::NotDirectory,
        Error::IsDirectory => FileServiceError::IsDirectory,
        Error::InvalidReadLength => FileServiceError::InvalidReadLength,
        Error::InvalidScanCursor => FileServiceError::InvalidScanCursor,
        Error::InvalidScanLimit => FileServiceError::InvalidScanLimit,
        Error::StaleRevision => FileServiceError::StaleRevision,
        Error::PassthroughWrite => FileServiceError::PassthroughWrite,
        Error::ContentUnavailable => FileServiceError::ContentUnavailable,
        Error::PermissionDenied | Error::Cancelled => FileServiceError::PermissionDenied,
        _ => FileServiceError::Io,
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs};

    use bytes::Bytes;
    use tokio::sync::mpsc;

    use super::*;
    use crate::{MemoryNetwork, allow_all};

    async fn request(
        sync: &mut FileSessions<u8, crate::MemoryTransport<u8>>,
        peer: u8,
        operation: FileOperation,
    ) -> Vec<FileResponse<u8>> {
        let (sender, mut receiver) = mpsc::channel(4);
        sync.receive_session(peer, operation, sender)
            .await
            .expect("session request should complete");
        let mut responses = Vec::new();
        while let Some(response) = receiver.recv().await {
            responses.push(response);
        }
        responses
    }

    #[tokio::test]
    async fn rejects_oversized_file_read_before_allocating() {
        let root = env::temp_dir().join(format!("file-system-{}", uuid::Uuid::now_v7()));
        let file_system = FileSystem::open(&root, 1_u8)
            .await
            .expect("file system should open");
        file_system
            .set_residency("", Residency::Full)
            .await
            .expect("full residency should be set");
        file_system
            .client()
            .write("file.txt", b"ok")
            .await
            .expect("file should be written");
        let mut sync = file_system.file_sessions(MemoryNetwork::new(16).transport(1), allow_all());
        let opened = request(
            &mut sync,
            2,
            FileOperation::Open(OpenRequest {
                path: "file.txt".to_owned(),
                revision: None,
            }),
        )
        .await;
        let [FileResponse::Opened { handle, .. }] = opened.as_slice() else {
            panic!("file should be opened");
        };
        let handle = handle.clone();
        assert_eq!(
            request(
                &mut sync,
                2,
                FileOperation::Read {
                    handle: handle.clone(),
                    offset: 0,
                    length: MAX_FILE_READ_LENGTH + 1,
                },
            )
            .await,
            [FileResponse::Error(FileServiceError::InvalidReadLength)]
        );
        assert_eq!(
            request(
                &mut sync,
                2,
                FileOperation::Read {
                    handle,
                    offset: 0,
                    length: 2,
                },
            )
            .await,
            [
                FileResponse::ReadChunk(Bytes::from_static(b"ok")),
                FileResponse::ReadEnd
            ]
        );
        fs::remove_dir_all(root).expect("test directory should be removed");
    }

    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "peer-scoped lifecycle fixture covers every session operation"
    )]
    async fn file_handles_are_scoped_to_requesting_peer() {
        let root = env::temp_dir().join(format!("file-system-{}", uuid::Uuid::now_v7()));
        let file_system = FileSystem::open(&root, 1_u8)
            .await
            .expect("file system should open");
        file_system
            .set_residency("", Residency::Full)
            .await
            .expect("full residency should be set");
        file_system
            .client()
            .write("file.txt", b"original")
            .await
            .expect("file should be written");
        file_system
            .client()
            .create_dir("dir")
            .await
            .expect("directory should be created");
        let network = MemoryNetwork::new(16);
        let mut sync = file_system.file_sessions(network.transport(1), allow_all());

        for path in ["file.txt", "dir"] {
            let opened = request(
                &mut sync,
                2,
                FileOperation::Open(OpenRequest {
                    path: path.to_owned(),
                    revision: None,
                }),
            )
            .await;
            let [
                FileResponse::Opened {
                    handle, revision, ..
                },
            ] = opened.as_slice()
            else {
                panic!("owner should open {path}");
            };
            let handle = handle.clone();
            let revision = *revision;

            let attempts = if path == "file.txt" {
                vec![
                    FileOperation::Read {
                        handle: handle.clone(),
                        offset: 0,
                        length: 8,
                    },
                    FileOperation::Write {
                        handle: handle.clone(),
                        expected_revision: revision,
                        offset: 0,
                        data: Bytes::from_static(b"intruder"),
                    },
                ]
            } else {
                vec![FileOperation::Scan {
                    handle: handle.clone(),
                    cursor: None,
                    limit: 1,
                }]
            };
            for operation in attempts.into_iter().chain([FileOperation::Close {
                handle: handle.clone(),
            }]) {
                assert_eq!(
                    request(&mut sync, 3, operation).await,
                    [FileResponse::Error(FileServiceError::NotFound)]
                );
            }
            let own_operation = if path == "file.txt" {
                FileOperation::Read {
                    handle: handle.clone(),
                    offset: 0,
                    length: 8,
                }
            } else {
                FileOperation::Scan {
                    handle: handle.clone(),
                    cursor: None,
                    limit: 1,
                }
            };
            assert!(!matches!(
                request(&mut sync, 2, own_operation).await.as_slice(),
                [FileResponse::Error(_)]
            ));

            let other = request(
                &mut sync,
                3,
                FileOperation::Open(OpenRequest {
                    path: path.to_owned(),
                    revision: None,
                }),
            )
            .await;
            let [
                FileResponse::Opened {
                    handle: other_handle,
                    ..
                },
            ] = other.as_slice()
            else {
                panic!("second peer should open {path}");
            };
            assert_eq!(&handle, other_handle);
            assert_eq!(
                request(
                    &mut sync,
                    3,
                    FileOperation::Close {
                        handle: handle.clone()
                    }
                )
                .await,
                [FileResponse::Closed]
            );
            assert_eq!(
                request(&mut sync, 2, FileOperation::Close { handle }).await,
                [FileResponse::Closed]
            );
        }
        assert_eq!(
            file_system
                .client()
                .read("file.txt")
                .await
                .expect("file should remain readable"),
            b"original"
        );
        fs::remove_dir_all(root).expect("test directory should be removed");
    }
}
