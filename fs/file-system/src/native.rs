use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf, absolute},
    sync::Arc,
};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

use bytes::Bytes;
use ofdb_kv::Database;
use ofdb_platform::BoxFuture;
use uuid::Uuid;

use crate::{
    Error,
    content::{ContentStore, StagedObject, current_revisions},
    managed_copy::{ManagedCopy, Storage},
    root::{Root, RootObject},
    staged_content::StagedContent,
};

/// Native root identity: a canonical directory, an advisory lease, and a durable
/// retirement marker.
struct NativeRoot {
    root: PathBuf,
    marker: PathBuf,
    lease: Option<File>,
    #[cfg(unix)]
    directory: Option<File>,
}

impl NativeRoot {
    fn new(root: PathBuf) -> Self {
        let marker = root.with_file_name(format!(
            ".{}.retired",
            root.file_name().expect("root name").to_string_lossy()
        ));
        Self {
            root,
            marker,
            lease: None,
            #[cfg(unix)]
            directory: None,
        }
    }

    fn acquire_lease(&mut self) -> Result<(), Error> {
        if self.lease.is_some() {
            return Ok(());
        }
        let path = self.marker.with_extension("lease");
        check_type(&path, false, true)?;
        let lease = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        lease.try_lock().map_err(io::Error::from)?;
        self.lease = Some(lease);
        Ok(())
    }

    #[cfg(unix)]
    fn check_identity(&self) -> Result<(), Error> {
        if let Some(directory) = &self.directory {
            let original = directory.metadata()?;
            let current = fs::symlink_metadata(&self.root)?;
            if !current.is_dir()
                || (current.dev(), current.ino()) != (original.dev(), original.ino())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "filesystem directory changed while owned",
                )
                .into());
            }
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn check_identity(&self) -> Result<(), Error> {
        Ok(())
    }

    #[cfg(unix)]
    fn release_identity(&mut self) {
        self.directory = None;
    }

    #[cfg(not(unix))]
    fn release_identity(&mut self) {}
}

impl Root for NativeRoot {
    fn check_available(&self) -> Result<(), Error> {
        self.check_identity()?;
        if self.root.canonicalize()? != self.root {
            return Err(Error::InvalidPath);
        }
        check_type(&self.root.join(".data"), true, false)?;
        check_type(&self.root.join("metadata.redb"), false, false)?;
        Ok(())
    }

    fn prepare(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async {
            self.acquire_lease()?;
            self.check_identity()?;
            #[cfg(unix)]
            if self.directory.is_none() && check_type(&self.root, true, true)? {
                self.directory = Some(File::open(&self.root)?);
            }
            Ok(())
        })
    }

    fn retired(&self) -> BoxFuture<'_, Result<bool, Error>> {
        Box::pin(async { check_type(&self.marker, false, true) })
    }

    fn retire(&self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            check_type(&self.marker, false, true)?;
            let marker = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&self.marker)?;
            marker.sync_all()?;
            File::open(self.marker.parent().expect("marker parent"))?.sync_all()?;
            Ok(())
        })
    }

    fn remove(&mut self) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            self.acquire_lease()?;
            self.check_identity()?;
            match fs::remove_dir_all(&self.root) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            self.release_identity();
            File::open(self.root.parent().expect("root parent"))?.sync_all()?;
            self.lease = None;
            Ok(())
        })
    }
}

/// Native content store: complete revisions under a content root, staged through a
/// temporary sibling and published by rename.
struct NativeContent {
    content_root: PathBuf,
}

impl NativeContent {
    fn path(&self, file_id: Uuid, revision: Uuid) -> Result<PathBuf, Error> {
        content_path(&self.content_root, file_id, revision)
    }
}

async fn reap_content(
    root: &Path,
    database: &Database,
    client: &ofdb_kv::Client,
) -> Result<(), Error> {
    let retained = current_revisions(database, client).await?;
    for directory in fs::read_dir(root)? {
        let directory = directory?;
        let Ok(file_id) = Uuid::try_parse(directory.file_name().to_str().unwrap_or_default())
        else {
            continue;
        };
        if !directory.file_type()?.is_dir() {
            continue;
        }
        let mut empty = true;
        for entry in fs::read_dir(directory.path())? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().unwrap_or_default();
            let orphan = Uuid::try_parse(name).map_or_else(
                |_| {
                    Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                },
                |revision| !retained.contains(&(file_id, revision)),
            );
            if orphan && entry.file_type()?.is_file() {
                fs::remove_file(entry.path())?;
            } else {
                empty = false;
            }
        }
        if empty {
            fs::remove_dir(directory.path())?;
        }
    }
    Ok(())
}

pub fn read_error(error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::NotFound {
        Error::ContentUnavailable
    } else {
        Error::Io(error)
    }
}

impl ContentStore for NativeContent {
    fn has(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<bool, Error>> {
        Box::pin(async move { Ok(self.path(file_id, revision)?.is_file()) })
    }

    fn content_len(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<u64, Error>> {
        Box::pin(async move {
            fs::metadata(self.path(file_id, revision)?)
                .map(|metadata| metadata.len())
                .map_err(read_error)
        })
    }

    fn read(&self, file_id: Uuid, revision: Uuid) -> BoxFuture<'_, Result<Vec<u8>, Error>> {
        Box::pin(async move { fs::read(self.path(file_id, revision)?).map_err(read_error) })
    }

    fn read_range(
        &self,
        file_id: Uuid,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> BoxFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            let mut file = File::open(self.path(file_id, revision)?).map_err(read_error)?;
            if let Err(error) = file.seek(SeekFrom::Start(offset)) {
                // Some offsets beyond EOF cannot be represented by the native seek.
                if error.kind() == io::ErrorKind::InvalidInput && offset >= file.metadata()?.len() {
                    return Ok(Bytes::new());
                }
                return Err(error.into());
            }
            let mut chunk = Vec::new();
            file.take(u64::from(length)).read_to_end(&mut chunk)?;
            Ok(Bytes::from(chunk))
        })
    }

    fn stage(
        &self,
        file_id: Uuid,
        revision: Uuid,
    ) -> BoxFuture<'_, Result<Box<dyn StagedObject>, Error>> {
        let content_root = self.content_root.clone();
        Box::pin(async move {
            let destination = content_path(&content_root, file_id, revision)?;
            Ok(Box::new(StagedContent::new(content_root, destination)?) as Box<dyn StagedObject>)
        })
    }

    fn remove(&self, file_id: Uuid) -> BoxFuture<'_, Result<(), Error>> {
        Box::pin(async move {
            let path = self.content_root.join(file_id.to_string());
            checked_content_root(&self.content_root)?;
            check_type(&path, true, true)?;
            match fs::remove_dir_all(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.into()),
            }
        })
    }
}

/// Opens the native managed copy for a filesystem root.
pub async fn open(root: &Path) -> Result<Arc<ManagedCopy>, Error> {
    open_inner(root, true, true).await
}

pub async fn open_replica(root: &Path) -> Result<Arc<ManagedCopy>, Error> {
    open_inner(root, true, false).await
}

pub async fn open_existing(root: &Path) -> Result<Arc<ManagedCopy>, Error> {
    open_inner(root, false, false).await
}

async fn open_inner(
    root: &Path,
    create: bool,
    create_parents: bool,
) -> Result<Arc<ManagedCopy>, Error> {
    check_type(root, true, create)?;
    let root = canonical_root(root, create_parents)?;
    let content_root = root.join(".data");
    let metadata = root.join("metadata.redb");
    check_type(&content_root, true, create)?;
    check_type(&metadata, false, create)?;
    let copy = locate(&root).await?;
    copy.observe_retirement().await?;
    copy.check()?;
    if copy.storage_is_open() {
        copy.check_available()?;
        return Ok(copy);
    }
    let mut native_root = copy.try_root()?;
    copy.check()?;
    native_root.prepare().await?;
    copy.check()?;
    let mut storage = copy.try_storage()?;
    copy.check()?;
    if storage.is_none() {
        if create {
            create_directory(&root)?;
            create_directory(&content_root)?;
            native_root.prepare().await?;
        }
        let database = Database::open_with_table(metadata, "metadata")
            .map_err(|error| Error::Metadata(error.to_string()))?;
        let client = database.client();
        reap_content(&content_root, &database, &client).await?;
        // Persist the .data and metadata.redb entries and the Replica root itself.
        File::open(&root)?.sync_all()?;
        File::open(root.parent().expect("root parent"))?.sync_all()?;
        *storage = Some(Storage {
            metadata: database,
            client,
            content: Arc::new(NativeContent { content_root }),
        });
    }
    drop(storage);
    drop(native_root);
    Ok(copy)
}

/// Permanently retires and removes the native managed copy at a filesystem root.
pub async fn remove_root(root: &Path) -> Result<(), Error> {
    let root = canonical_root(root, true)?;
    locate(&root).await?.remove().await
}

pub async fn remove_replica(root: &Path) -> Result<(), Error> {
    let root = canonical_root(root, false)?;
    let key = root.to_string_lossy();
    let copy = locate(&root).await?;
    copy.remove().await?;
    let mut native = NativeRoot::new(root.clone());
    native.acquire_lease()?;
    fs::remove_file(&native.marker)?;
    File::open(root.parent().expect("root parent"))?.sync_all()?;
    ManagedCopy::forget(&key, &copy);
    Ok(())
}

fn create_directory(path: &Path) -> Result<(), Error> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            check_type(path, true, false)?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn checked_content_root(root: &Path) -> Result<(), Error> {
    if root.canonicalize().map_err(read_error)? != root {
        return Err(Error::InvalidPath);
    }
    check_type(root, true, false)?;
    Ok(())
}

pub fn content_path(root: &Path, file_id: Uuid, revision: Uuid) -> Result<PathBuf, Error> {
    checked_content_root(root)?;
    let directory = root.join(file_id.to_string());
    check_type(&directory, true, true)?;
    let path = directory.join(revision.to_string());
    check_type(&path, false, true)?;
    Ok(path)
}

fn check_type(path: &Path, directory: bool, allow_missing: bool) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata)
            if if directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            } =>
        {
            Ok(true)
        }
        Ok(_) => Err(Error::InvalidPath),
        Err(error) if allow_missing && error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn canonical_root(root: &Path, create_parents: bool) -> Result<PathBuf, Error> {
    let root = absolute(root)?;
    let parent = root.parent().ok_or(Error::InvalidPath)?;
    if create_parents {
        fs::create_dir_all(parent)?;
    }
    let canonical_parent = parent.canonicalize()?;
    if !create_parents && parent != canonical_parent {
        return Err(Error::InvalidPath);
    }
    let root = canonical_parent.join(root.file_name().ok_or(Error::InvalidPath)?);
    match fs::symlink_metadata(&root) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(Error::InvalidPath),
        Ok(_) => Ok(root),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(root),
        Err(error) => Err(error.into()),
    }
}

async fn locate(root: &Path) -> Result<Arc<ManagedCopy>, Error> {
    let key = root.to_str().ok_or(Error::InvalidPath)?.to_owned();
    ManagedCopy::shared(key, move |key| {
        let root = PathBuf::from(key);
        Box::pin(async move { Ok(Box::new(NativeRoot::new(root)) as Box<dyn RootObject>) })
    })
    .await
}
