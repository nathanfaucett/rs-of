use std::{
    error::Error,
    fmt,
    sync::{Arc, Mutex},
};

use file_system::{Entry, FileClient, FileKind, FileSystem, OpenRequest};
use of_model::storage::{
    contract::{
        request::StorageRequest,
        response::{StorageEntry, StorageErrorCode, StorageResponse},
    },
    namespace::StorageNamespace,
    session::StorageSession,
};
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    local_copy::LocalCopyPolicy,
    scoped_file_system::{ContentReader, ScopedFileSystem, ScopedFileSystemRuntime},
};

pub struct StorageService<PeerId>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    file_system: Arc<FileSystem<PeerId>>,
}

impl<PeerId> fmt::Debug for StorageService<PeerId>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StorageService").finish_non_exhaustive()
    }
}

impl<PeerId> Clone for StorageService<PeerId>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn clone(&self) -> Self {
        Self {
            file_system: Arc::clone(&self.file_system),
        }
    }
}

impl<PeerId> StorageService<PeerId>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    #[must_use]
    pub const fn new(file_system: Arc<FileSystem<PeerId>>) -> Self {
        Self { file_system }
    }

    /// Executes a filesystem request.
    ///
    /// # Errors
    ///
    /// Returns an error if the operation is denied or the filesystem operation fails.
    pub async fn execute(
        &self,
        request: StorageRequest,
    ) -> Result<StorageResponse, StorageServiceError> {
        execute(&self.file_system, request).await
    }

    /// Opens a filesystem read stream.
    ///
    /// # Errors
    ///
    /// Returns an error if the path is unavailable or the stream cannot be opened.
    pub async fn stream(
        &self,
        path: &str,
        chunk_size: usize,
    ) -> Result<file_system::ReadStream, StorageServiceError> {
        self.file_system
            .client()
            .stream(path, chunk_size)
            .await
            .map_err(StorageServiceError::FileSystem)
    }
}

impl<PeerId> StorageSession for StorageService<PeerId>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    async fn execute_session(&self, request: StorageRequest) -> StorageResponse {
        self.execute(request)
            .await
            .unwrap_or_else(StorageServiceError::response)
    }
}

pub struct ScopedStorageService<PeerId, S>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    scope: S,
    resource_id: file_system::FileSystemId,
    generation: u64,
    content_reader: Arc<Mutex<Option<ContentReader>>>,
    local_copies: Arc<LocalCopyPolicy>,
    file_system: Arc<ScopedFileSystem<PeerId>>,
}

impl<PeerId, S> fmt::Debug for ScopedStorageService<PeerId, S>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopedStorageService")
            .finish_non_exhaustive()
    }
}

impl<PeerId, S> ScopedStorageService<PeerId, S>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: StorageNamespace + Send + Sync + 'static,
{
    /// Opens a Resource-scoped storage service.
    ///
    /// # Errors
    ///
    /// Returns an error if the Resource or its local generation is unavailable.
    pub async fn open_resource(
        runtime: &ScopedFileSystemRuntime<PeerId>,
        scope: S,
        resource_id: file_system::FileSystemId,
    ) -> Result<Self, StorageServiceError> {
        let generation = runtime
            .local_copies
            .generation(&scope, resource_id.as_uuid())
            .map_err(|error| StorageServiceError::Scope(error.to_string()))?;
        let file_system = runtime
            .open_resource(&scope, resource_id)
            .await
            .map_err(StorageServiceError::Scope)?;
        runtime
            .local_copies
            .require_generation(&scope, resource_id.as_uuid(), generation)
            .map_err(|error| StorageServiceError::Scope(error.to_string()))?;
        Ok(Self {
            scope,
            resource_id,
            generation,
            content_reader: Arc::clone(&runtime.content_reader),
            local_copies: Arc::clone(&runtime.local_copies),
            file_system,
        })
    }

    fn require_local_copy(&self) -> Result<(), StorageServiceError> {
        self.local_copies
            .require_generation(&self.scope, self.resource_id.as_uuid(), self.generation)
            .map_err(|error| StorageServiceError::Scope(error.to_string()))
    }

    /// Executes a request against the scoped Resource.
    ///
    /// # Errors
    ///
    /// Returns an error if authorization, Residency, content retrieval, or the operation fails.
    pub async fn execute(
        &self,
        request: StorageRequest,
    ) -> Result<StorageResponse, StorageServiceError> {
        self.require_local_copy()?;
        if let StorageRequest::Read { path } = &request
            && self
                .file_system
                .residency(path)
                .map_err(StorageServiceError::FileSystem)?
                == file_system::Residency::Passthrough
        {
            let reader = self
                .content_reader
                .lock()
                .map_err(|_error| {
                    StorageServiceError::Scope("content reader lock poisoned".into())
                })?
                .clone()
                .ok_or(StorageServiceError::FileSystem(
                    file_system::Error::ContentUnavailable,
                ))?;
            let revision = self
                .file_system
                .client()
                .revision(path)
                .await
                .map_err(StorageServiceError::FileSystem)?;
            let content = reader(
                self.scope.user_sub().to_owned(),
                self.scope.application_id(),
                self.resource_id,
                OpenRequest {
                    path: path.clone(),
                    revision: Some(revision),
                },
            )
            .await
            .map_err(|_e| {
                StorageServiceError::FileSystem(file_system::Error::ContentUnavailable)
            })?;
            self.require_local_copy()?;
            self.file_system
                .residency(path)
                .map_err(StorageServiceError::FileSystem)?;
            return Ok(StorageResponse::Read { content });
        }
        execute(&self.file_system, request).await
    }

    /// Opens a read stream for a Full-Residency scoped Resource.
    ///
    /// # Errors
    ///
    /// Returns an error if the local copy is retired, content is remote, or the stream fails.
    pub async fn stream(
        &self,
        path: &str,
        chunk_size: usize,
    ) -> Result<file_system::ReadStream, StorageServiceError> {
        self.require_local_copy()?;
        if self
            .file_system
            .residency(path)
            .map_err(StorageServiceError::FileSystem)?
            == file_system::Residency::Passthrough
        {
            return Err(StorageServiceError::FileSystem(
                file_system::Error::ContentUnavailable,
            ));
        }
        self.file_system
            .client()
            .stream(path, chunk_size)
            .await
            .map_err(StorageServiceError::FileSystem)
    }
}

impl<PeerId, S> StorageSession for ScopedStorageService<PeerId, S>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
    S: StorageNamespace + Send + Sync + 'static,
{
    async fn execute_session(&self, request: StorageRequest) -> StorageResponse {
        self.execute(request)
            .await
            .unwrap_or_else(StorageServiceError::response)
    }
}

#[cfg(test)]
mod policy_tests {
    use std::{env, fs, sync::Arc};

    use of_model::{id::Id, storage::contract::request::StorageRequest};

    use crate::service::StorageService;

    #[tokio::test]
    async fn passthrough_service_cannot_delete_or_rename_metadata() {
        let root = env::temp_dir().join(format!("passthrough-service-{}", Id::now_v7()));
        let filesystem = Arc::new(
            file_system::FileSystem::open(&root, 1_u8)
                .await
                .expect("filesystem"),
        );
        filesystem
            .set_residency("", file_system::Residency::Full)
            .await
            .expect("Full");
        filesystem
            .client()
            .write("original.txt", b"retain metadata")
            .await
            .expect("source");
        filesystem
            .set_residency("", file_system::Residency::Passthrough)
            .await
            .expect("Passthrough");
        let service = StorageService::new(Arc::clone(&filesystem));
        service
            .execute(StorageRequest::Delete {
                path: "original.txt".into(),
            })
            .await
            .unwrap_err();
        service
            .execute(StorageRequest::Rename {
                from: "original.txt".into(),
                to: "renamed.txt".into(),
            })
            .await
            .unwrap_err();
        filesystem.client().entry("original.txt").await.unwrap();
        filesystem.client().entry("renamed.txt").await.unwrap_err();
        drop(service);
        drop(filesystem);
        fs::remove_dir_all(root).expect("remove fixture");
    }
}

async fn execute<PeerId>(
    file_system: &FileSystem<PeerId>,
    request: StorageRequest,
) -> Result<StorageResponse, StorageServiceError>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    match &request {
        StorageRequest::Write { path, .. }
        | StorageRequest::Append { path, .. }
        | StorageRequest::Delete { path }
        | StorageRequest::CreateDir { path } => require_full(file_system, path)?,
        StorageRequest::Rename { from, to } => {
            require_full(file_system, from)?;
            require_full(file_system, to)?;
        }
        _ => {}
    }
    let files = file_system.client();
    match request {
        StorageRequest::Read { path } => Ok(StorageResponse::Read {
            content: files
                .read(&path)
                .await
                .map_err(StorageServiceError::FileSystem)?,
        }),
        StorageRequest::Write { path, content } => Ok(StorageResponse::Written {
            entry: storage_entry(
                &files,
                files
                    .write(&path, &content)
                    .await
                    .map_err(StorageServiceError::FileSystem)?,
            )
            .await?,
        }),
        StorageRequest::Append { path, content } => {
            files
                .append(&path, &content)
                .await
                .map_err(StorageServiceError::FileSystem)?;
            Ok(StorageResponse::Appended {
                entry: storage_entry(
                    &files,
                    files
                        .entry(&path)
                        .await
                        .map_err(StorageServiceError::FileSystem)?,
                )
                .await?,
            })
        }
        StorageRequest::Delete { path } => {
            files
                .delete(&path)
                .await
                .map_err(StorageServiceError::FileSystem)?;
            Ok(StorageResponse::Deleted)
        }
        StorageRequest::CreateDir { path } => Ok(StorageResponse::DirectoryCreated {
            entry: storage_entry(
                &files,
                files
                    .create_dir(&path)
                    .await
                    .map_err(StorageServiceError::FileSystem)?,
            )
            .await?,
        }),
        StorageRequest::Rename { from, to } => {
            files
                .rename(&from, &to)
                .await
                .map_err(StorageServiceError::FileSystem)?;
            Ok(StorageResponse::Renamed)
        }
        StorageRequest::Entry { path } => Ok(StorageResponse::Entry {
            entry: storage_entry(
                &files,
                files
                    .entry(&path)
                    .await
                    .map_err(StorageServiceError::FileSystem)?,
            )
            .await?,
        }),
        StorageRequest::List { path } => {
            let mut entries = Vec::new();
            for entry in files
                .list(&path)
                .await
                .map_err(StorageServiceError::FileSystem)?
            {
                entries.push(storage_entry(&files, entry).await?);
            }
            Ok(StorageResponse::Listed { entries })
        }
    }
}

fn require_full<PeerId>(
    filesystem: &FileSystem<PeerId>,
    path: &str,
) -> Result<(), StorageServiceError>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    if filesystem
        .residency(path)
        .map_err(StorageServiceError::FileSystem)?
        != file_system::Residency::Full
    {
        return Err(StorageServiceError::FileSystem(
            file_system::Error::PassthroughWrite,
        ));
    }
    Ok(())
}

async fn storage_entry<PeerId>(
    files: &FileClient<PeerId>,
    entry: Entry<PeerId>,
) -> Result<StorageEntry, StorageServiceError>
where
    PeerId: Clone + fmt::Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    let size = if entry.meta.kind == FileKind::File {
        files
            .read(&entry.path)
            .await
            .map_err(StorageServiceError::FileSystem)?
            .len() as u64
    } else {
        0
    };
    Ok(StorageEntry {
        name: entry.path,
        hash: entry.meta.revision.to_string(),
        size,
        local: entry.meta.local,
    })
}

#[derive(Debug)]
pub enum StorageServiceError {
    FileSystem(file_system::Error),
    Scope(String),
}

impl StorageServiceError {
    fn response(self) -> StorageResponse {
        let code = match self {
            Self::FileSystem(file_system::Error::ContentUnavailable) => {
                StorageErrorCode::ContentUnavailable
            }
            _ => StorageErrorCode::OperationFailed,
        };
        StorageResponse::Error { code }
    }
}

impl fmt::Display for StorageServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileSystem(error) => error.fmt(f),
            Self::Scope(error) => f.write_str(error),
        }
    }
}

impl Error for StorageServiceError {}

#[cfg(test)]
mod tests {
    use std::{env, fs, process, sync::Arc};

    use file_system::{FileSystem, Residency};
    use of_model::storage::contract::{request::StorageRequest, response::StorageResponse};

    use crate::service::StorageService;

    #[tokio::test]
    async fn dispatches_scoped_file_system_operations() {
        let root = env::temp_dir().join(format!("storage-service-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let file_system = Arc::new(FileSystem::open(&root, 1_u8).await.unwrap());
        file_system
            .set_residency("", Residency::Full)
            .await
            .unwrap();
        let service = StorageService::new(Arc::clone(&file_system));

        assert!(matches!(
            service
                .execute(StorageRequest::Write {
                    path: "notes/today.txt".into(),
                    content: b"hello".to_vec()
                })
                .await,
            Ok(StorageResponse::Written { .. })
        ));
        assert_eq!(
            service
                .execute(StorageRequest::Read {
                    path: "notes/today.txt".into()
                })
                .await
                .unwrap(),
            StorageResponse::Read {
                content: b"hello".to_vec()
            }
        );
        assert!(matches!(
            service
                .execute(StorageRequest::Append {
                    path: "notes/today.txt".into(),
                    content: b"!".to_vec()
                })
                .await,
            Ok(StorageResponse::Appended { .. })
        ));
        assert_eq!(
            service
                .execute(StorageRequest::Read {
                    path: "notes/today.txt".into()
                })
                .await
                .expect("read appended file"),
            StorageResponse::Read {
                content: b"hello!".to_vec()
            }
        );
        assert!(matches!(
            service
                .execute(StorageRequest::CreateDir {
                    path: "notes/sub".into()
                })
                .await,
            Ok(StorageResponse::DirectoryCreated { .. })
        ));
        assert!(matches!(
            service
                .execute(StorageRequest::Entry {
                    path: "notes/sub".into()
                })
                .await,
            Ok(StorageResponse::Entry { entry }) if entry.size == 0
        ));
        assert!(matches!(
            service
                .execute(StorageRequest::Rename {
                    from: "notes/today.txt".into(),
                    to: "notes/renamed.txt".into()
                })
                .await,
            Ok(StorageResponse::Renamed)
        ));
        assert!(matches!(
            service
                .execute(StorageRequest::List {
                    path: "notes".into()
                })
                .await,
            Ok(StorageResponse::Listed { entries }) if entries.len() == 2
        ));
        service.stream("notes/renamed.txt", 1).await.unwrap();
        assert!(matches!(
            service
                .execute(StorageRequest::Delete {
                    path: "notes/renamed.txt".into()
                })
                .await,
            Ok(StorageResponse::Deleted)
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn passthrough_rejects_writes() {
        let root = env::temp_dir().join(format!("storage-service-passthrough-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let service = StorageService::new(Arc::new(FileSystem::open(&root, 1_u8).await.unwrap()));
        service
            .execute(StorageRequest::Write {
                path: "note.txt".into(),
                content: Vec::new(),
            })
            .await
            .unwrap_err();
        let _ = fs::remove_dir_all(root);
    }
}
