use core::fmt;
use std::{
    fs,
    io::{self, Write},
    ops::{Deref, DerefMut},
    path::{Component, Path, PathBuf, absolute},
    sync::{Arc, Mutex as StdMutex, Weak},
};

use async_lock::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use futures::future::{AbortHandle, Abortable};

use crate::shared::SharedNamespace;

#[derive(Clone)]
pub struct NativeResource<R> {
    inner: Arc<Inner<R>>,
}

impl<R> fmt::Debug for NativeResource<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeResource")
            .field("inner", &self.inner)
            .finish()
    }
}

struct Inner<R> {
    location: Location,
    location_check: Option<Box<dyn Fn() -> io::Result<()> + Send + Sync>>,
    removal_complete: Mutex<bool>,
    backend: RwLock<Option<R>>,
    state: StdMutex<State>,
}

impl<R> fmt::Debug for Inner<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inner")
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
enum Location {
    File {
        path: PathBuf,
        identity: Option<String>,
        #[cfg(target_os = "linux")]
        directory: Arc<fs::File>,
    },
    Shared(SharedNamespace),
}

#[derive(Default)]
struct State {
    retired: bool,
    sessions_fenced: bool,
    hosted: bool,
    transactions: Vec<Weak<dyn Erase + Send + Sync>>,
    sessions: Vec<Weak<AbortHandle>>,
}

impl State {
    fn fence_sessions(&mut self) {
        self.sessions_fenced = true;
        self.abort_sessions();
    }

    fn abort_sessions(&mut self) {
        for session in self.sessions.drain(..) {
            if let Some(session) = session.upgrade() {
                session.abort();
            }
        }
    }
}

trait Erase {
    fn erase(&self) -> bool;
}

impl<T: Send> Erase for Mutex<Option<T>> {
    fn erase(&self) -> bool {
        self.try_lock().is_some_and(|mut transaction| {
            transaction.take();
            true
        })
    }
}

pub fn retired_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "native resource is retired",
    )
}

fn marker(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".ofdb-retired");
    PathBuf::from(name)
}

// ponytail: namespace IO is serialized process-wide; use per-path locks if open/retire throughput matters.
static NAMESPACE: StdMutex<()> = StdMutex::new(());

/// Opens a database only when its permanent retirement fence is absent.
///
/// # Errors
///
/// Returns an error for invalid paths, retired resources, or database open failures.
///
/// # Panics
///
/// Panics if the process-wide namespace lock is poisoned.
pub fn open_unretired(path: &Path, create: bool) -> io::Result<redb::Database> {
    let _namespace = NAMESPACE.lock().expect("native namespace lock");
    check_not_retired(path)?;
    if create {
        redb::Database::create(path).map_err(io::Error::other)
    } else {
        redb::Database::open(path).map_err(io::Error::other)
    }
}

fn check_not_retired(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "resource must be a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    match fs::symlink_metadata(marker(path)) {
        Ok(_) => Err(retired_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn sync_parent(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::File::open(parent)?.sync_all()
}

pub fn file_identity(path: &Path) -> io::Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "resource must be a regular file",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!(
            "ofdb-retired-v1 {} {}\n",
            metadata.dev(),
            metadata.ino()
        ))
    }
    #[cfg(not(unix))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native retirement requires Unix file identity",
        ))
    }
}

fn read_record(path: &Path) -> io::Result<String> {
    let marker_path = marker(path);
    if !fs::symlink_metadata(&marker_path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "retirement marker must be a regular file",
        ));
    }
    let header = fs::read_to_string(marker_path)?;
    if !header.starts_with("ofdb-retired-v1 ") || header.split_whitespace().count() != 3 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid retirement marker",
        ));
    }
    Ok(header)
}

/// Resumes exact-file cleanup. A native lock probe refuses cleanup while another
/// owner still holds persistence. The permanent marker fences ordinary opens.
///
/// # Errors
///
/// Returns an error when identity validation, locking, or owned-file removal fails.
///
/// # Panics
///
/// Panics if the process-wide namespace lock is poisoned.
pub fn remove_retired(path: impl AsRef<Path>) -> io::Result<()> {
    remove_retired_with_probe(path.as_ref(), |path| {
        redb::Database::open(path)
            .map(drop)
            .map_err(io::Error::other)
    })
}

fn remove_retired_with_probe(
    path: &Path,
    probe: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let _namespace = NAMESPACE.lock().expect("native namespace lock");
    let identity = read_record(path)?;
    if matches_file(path, &identity)? {
        probe(path)?;
        if matches_file(path, &identity)? {
            fs::remove_file(path)?;
        }
    }
    sync_parent(path)
}

fn matches_file(path: &Path, identity: &str) -> io::Result<bool> {
    match file_identity(path) {
        Ok(actual) if actual == identity => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "resource file identity changed",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

impl<R: Clone + Send + Sync> NativeResource<R> {
    /// Creates a file-backed native resource.
    ///
    /// # Errors
    ///
    /// Returns an error when the path or file identity cannot be inspected.
    pub fn new(path: impl AsRef<Path>, backend: R) -> io::Result<Self> {
        Self::new_checked(path, backend, None)
    }

    /// Creates a native resource with an optional owner location check for staging.
    ///
    /// # Errors
    ///
    /// Returns an error if the owner check or file inspection fails.
    pub fn new_checked(
        path: impl AsRef<Path>,
        backend: R,
        location_check: Option<Box<dyn Fn() -> io::Result<()> + Send + Sync>>,
    ) -> io::Result<Self> {
        let path = absolute(path)?;
        #[cfg(target_os = "linux")]
        let directory = Arc::new(fs::File::open(path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid Replica file path")
        })?)?);
        let identity = match file_identity(&path) {
            Ok(identity) => Some(identity),
            Err(error) if error.kind() == io::ErrorKind::Unsupported => None,
            Err(error) => return Err(error),
        };
        if let Some(check) = &location_check {
            check()?;
        }
        Ok(Self {
            inner: Arc::new(Inner {
                location: Location::File {
                    path,
                    identity,
                    #[cfg(target_os = "linux")]
                    directory,
                },
                location_check,
                removal_complete: Mutex::new(false),
                backend: RwLock::new(Some(backend)),
                state: StdMutex::new(State::default()),
            }),
        })
    }

    #[must_use]
    pub fn shared_namespace(&self) -> Option<SharedNamespace> {
        match &self.inner.location {
            Location::Shared(namespace) => Some(namespace.clone()),
            Location::File { .. } => None,
        }
    }

    /// Returns the checked directory handle of a dedicated Replica, or `None` for shared storage.
    ///
    /// # Errors
    ///
    /// Returns an error if dedicated staging is unsupported or the owner, directory,
    /// or file is no longer available at its opened location.
    pub fn dedicated_stage_directory(&self) -> io::Result<Option<Arc<fs::File>>> {
        let Location::File { path, identity, .. } = &self.inner.location else {
            return Ok(None);
        };
        if let Some(check) = &self.inner.location_check {
            check()?;
        }
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Replica path must not contain parent traversal",
            ));
        }
        check_not_retired(path)?;
        for directory in path.ancestors().skip(1) {
            if !fs::symlink_metadata(directory)?.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Replica parent must be a directory without symlinks",
                ));
            }
        }
        if let Some(identity) = identity
            && !matches_file(path, identity)?
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Replica file is unavailable",
            ));
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;

            let Location::File { directory, .. } = &self.inner.location else {
                unreachable!()
            };
            let original = directory.metadata()?;
            let parent = path.parent().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid Replica file path")
            })?;
            let current = fs::symlink_metadata(parent)?;
            if !current.is_dir()
                || (original.dev(), original.ino()) != (current.dev(), current.ino())
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Replica parent identity changed",
                ));
            }
            Ok(Some(Arc::clone(directory)))
        }
        #[cfg(not(target_os = "linux"))]
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "dedicated SQL staging requires Linux O_TMPFILE",
        ))
    }

    /// Inspects an available backend without waiting for retirement.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend is retiring or absent.
    pub fn inspect<T>(&self, read: impl FnOnce(&R) -> T) -> io::Result<T> {
        let backend = self
            .inner
            .backend
            .try_read()
            .ok_or_else(|| io::Error::new(io::ErrorKind::WouldBlock, "resource is retiring"))?;
        backend.as_ref().map(read).ok_or_else(retired_error)
    }

    /// Admits a read operation while the resource remains active.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource is retired.
    pub async fn read(&self) -> io::Result<ResourceGuard<'_, R>> {
        self.admit().await
    }

    async fn admit(&self) -> io::Result<ResourceGuard<'_, R>> {
        if let Location::Shared(namespace) = &self.inner.location {
            namespace.check()?;
        }
        if self
            .inner
            .state
            .lock()
            .expect("resource state lock")
            .retired
        {
            return Err(retired_error());
        }
        let guard = self.inner.backend.read().await;
        if self
            .inner
            .state
            .lock()
            .expect("resource state lock")
            .retired
            || guard.is_none()
        {
            return Err(retired_error());
        }
        Ok(ResourceGuard { backend: guard })
    }

    /// Registers a transaction for coordinated retirement.
    ///
    /// # Panics
    ///
    /// Panics if the resource state lock is poisoned.
    pub fn transaction<T: Send + 'static>(&self, transaction: T) -> NativeTransaction<R, T> {
        let slot = Arc::new(Mutex::new(Some(transaction)));
        let erased = Arc::clone(&slot);
        let erased: Arc<dyn Erase + Send + Sync> = erased;
        let mut state = self.inner.state.lock().expect("resource state lock");
        state
            .transactions
            .retain(|transaction| transaction.strong_count() != 0);
        state.transactions.push(Arc::downgrade(&erased));
        drop(state);
        NativeTransaction {
            owner: self.clone(),
            slot,
        }
    }

    /// Marks unmanaged hosting as active for the duration of an operation.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource has already retired.
    ///
    /// # Panics
    ///
    /// Panics if the resource state lock is poisoned.
    pub async fn hosting<F: Future + Send>(&self, operation: F) -> io::Result<F::Output> {
        {
            let mut state = self.inner.state.lock().expect("resource state lock");
            if state.retired {
                return Err(retired_error());
            }
            state.hosted = true;
        };
        Ok(operation.await)
    }

    /// Acquires the backend for unmanaged hosting.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource is retired.
    pub async fn hosting_backend(&self) -> io::Result<ResourceGuard<'_, R>> {
        self.admit().await
    }

    /// Cancels active sessions and denies new sessions on this handle without removing data.
    ///
    /// # Panics
    ///
    /// Panics if the resource state lock is poisoned.
    pub fn fence_sessions(&self) {
        self.inner
            .state
            .lock()
            .expect("resource state lock")
            .fence_sessions();
    }

    #[allow(
        clippy::map_err_ignore,
        reason = "an aborted session has one stable retirement error"
    )]
    /// Runs an operation that retirement can abort.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource retires before or during the operation.
    ///
    /// # Panics
    ///
    /// Panics if the resource state lock is poisoned.
    pub async fn session<F: Future + Send>(&self, operation: F) -> io::Result<F::Output> {
        let (handle, registration) = AbortHandle::new_pair();
        let handle = Arc::new(handle);
        {
            let mut state = self.inner.state.lock().expect("resource state lock");
            if state.sessions_fenced {
                return Err(retired_error());
            }
            state.sessions.retain(|session| session.strong_count() != 0);
            state.sessions.push(Arc::downgrade(&handle));
        };
        let result = Abortable::new(operation, registration)
            .await
            .map_err(|_| retired_error());
        drop(handle);
        result
    }

    /// Aborts running sessions, drains admitted operations and excludes new ones until the
    /// returned guard is dropped. A last check and the retirement can thus be one step for
    /// every other owner. An aborted session can start again if the resource does not retire.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource is retired or has unmanaged hosting.
    ///
    /// # Panics
    ///
    /// Panics if the resource state lock is poisoned.
    pub async fn exclusive(&self) -> io::Result<ExclusiveGuard<'_, R>> {
        self.inner
            .state
            .lock()
            .expect("resource state lock")
            .abort_sessions();
        let backend = self.inner.backend.write().await;
        let (retired, hosted) = {
            let state = self.inner.state.lock().expect("resource state lock");
            (state.retired, state.hosted)
        };
        if retired || backend.is_none() {
            return Err(retired_error());
        }
        if hosted {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unmanaged hosting prevents retirement",
            ));
        }
        Ok(ExclusiveGuard {
            backend,
            state: &self.inner.state,
        })
    }

    /// Retires the resource and removes its owned persistence.
    ///
    /// # Errors
    ///
    /// Returns an error when hosting is unmanaged or retirement and cleanup fail.
    ///
    /// # Panics
    ///
    /// Panics if resource locks are poisoned or transaction draining fails.
    pub async fn retire_and_remove(&self) -> io::Result<()> {
        if let Location::Shared(namespace) = &self.inner.location {
            {
                let mut state = self.inner.state.lock().expect("resource state lock");
                if state.hosted {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "unmanaged hosting prevents namespace retirement",
                    ));
                }
                state.retired = true;
                state.fence_sessions();
                for transaction in &state.transactions {
                    if let Some(transaction) = transaction.upgrade() {
                        transaction.erase();
                    }
                }
            }
            let mut backend = self.inner.backend.write().await;
            {
                let mut state = self.inner.state.lock().expect("resource state lock");
                for transaction in state.transactions.drain(..) {
                    if let Some(transaction) = transaction.upgrade() {
                        transaction.erase();
                    }
                }
            }
            namespace.retire().await?;
            backend.take();
            drop(backend);
            return Ok(());
        }
        let Location::File { path, identity, .. } = &self.inner.location else {
            unreachable!()
        };
        let mut removal_complete = self.inner.removal_complete.lock().await;
        if *removal_complete {
            return Err(retired_error());
        }
        if identity.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native retirement requires Unix file identity",
            ));
        }
        {
            let mut state = self.inner.state.lock().expect("resource state lock");
            if state.hosted {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "native hosting issued unmanaged backend handles; close hosting and reopen the resource before retirement",
                ));
            }
            state.retired = true;
            state.fence_sessions();
            self.persist_retirement()?;
            for transaction in &state.transactions {
                if let Some(transaction) = transaction.upgrade() {
                    transaction.erase();
                }
            }
        }
        let mut backend = self.inner.backend.write().await;
        let mut state = self.inner.state.lock().expect("resource state lock");
        for transaction in state.transactions.drain(..) {
            if let Some(transaction) = transaction.upgrade() {
                assert!(
                    transaction.erase(),
                    "retirement drained transaction operations"
                );
            }
        }
        drop(state);
        backend.take();
        drop(backend);
        remove_retired(path)?;
        *removal_complete = true;
        drop(removal_complete);
        Ok(())
    }

    fn persist_retirement(&self) -> io::Result<()> {
        let Location::File { path, identity, .. } = &self.inner.location else {
            unreachable!()
        };
        let _namespace = NAMESPACE.lock().expect("native namespace lock");
        let marker_path = marker(path);
        let identity = identity
            .as_ref()
            .expect("retirement requires native file identity");
        match read_record(path) {
            Ok(expected) if &expected == identity => {
                fs::File::open(&marker_path)?.sync_all()?;
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "retirement marker identity mismatch",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if file_identity(path)? != *identity {
                    return Err(retired_error());
                }
                let parent = marker_path.parent().expect("resource has parent");
                let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
                temporary.write_all(identity.as_bytes())?;
                temporary.as_file().sync_all()?;
                temporary
                    .persist_noclobber(&marker_path)
                    .map_err(|error| error.error)?;
            }
            Err(error) => return Err(error),
        }
        sync_parent(path)
    }
}

pub struct ResourceGuard<'a, R> {
    backend: RwLockReadGuard<'a, Option<R>>,
}

impl<R> fmt::Debug for ResourceGuard<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceGuard").finish_non_exhaustive()
    }
}

impl<R> Deref for ResourceGuard<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        self.backend
            .as_ref()
            .expect("admitted resource owns backend")
    }
}

/// Sole access to a resource, from [`NativeResource::exclusive`].
pub struct ExclusiveGuard<'a, R> {
    backend: RwLockWriteGuard<'a, Option<R>>,
    state: &'a StdMutex<State>,
}

impl<R> fmt::Debug for ExclusiveGuard<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExclusiveGuard").finish_non_exhaustive()
    }
}

impl<R> Deref for ExclusiveGuard<'_, R> {
    type Target = R;
    fn deref(&self) -> &R {
        self.backend
            .as_ref()
            .expect("exclusive resource owns backend")
    }
}

impl<R> ExclusiveGuard<'_, R> {
    /// Permanently refuses every later operation of this process, without removing data.
    /// [`NativeResource::retire_and_remove`] then removes the persistence.
    ///
    /// # Panics
    ///
    /// Panics if the resource state lock is poisoned.
    pub fn retire(self) {
        let mut state = self.state.lock().expect("resource state lock");
        state.retired = true;
        state.fence_sessions();
    }
}

pub struct NativeTransaction<R, T> {
    owner: NativeResource<R>,
    slot: Arc<Mutex<Option<T>>>,
}

impl<R, T> fmt::Debug for NativeTransaction<R, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeTransaction").finish_non_exhaustive()
    }
}

impl<R: Clone + Send + Sync, T: Send> NativeTransaction<R, T> {
    /// Acquires a live transaction guard.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource or transaction has retired.
    pub async fn read(&self) -> io::Result<TransactionGuard<'_, R, T>> {
        let owner = self.owner.admit().await?;
        let slot = self.slot.lock().await;
        if slot.is_none() {
            return Err(retired_error());
        }
        Ok(TransactionGuard {
            _owner: owner,
            slot,
        })
    }

    /// Takes ownership of a live transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource or transaction has retired.
    pub async fn take(&self) -> io::Result<(ResourceGuard<'_, R>, T)> {
        let owner = self.owner.admit().await?;
        let transaction = self.slot.lock().await.take().ok_or_else(retired_error)?;
        Ok((owner, transaction))
    }
}

pub struct TransactionGuard<'a, R, T> {
    _owner: ResourceGuard<'a, R>,
    slot: MutexGuard<'a, Option<T>>,
}

impl<R, T> fmt::Debug for TransactionGuard<'_, R, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransactionGuard").finish_non_exhaustive()
    }
}

impl<R, T> Deref for TransactionGuard<'_, R, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.slot.as_ref().expect("admitted transaction")
    }
}
impl<R, T> DerefMut for TransactionGuard<'_, R, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.slot.as_mut().expect("admitted transaction")
    }
}

impl<R: Clone + Send + Sync + 'static> NativeResource<R> {
    /// Creates or reuses a shared native resource.
    ///
    /// # Errors
    ///
    /// Returns an error when the namespace is retired or its owner type conflicts.
    ///
    /// # Panics
    ///
    /// Panics if a namespace or resource lock is poisoned.
    pub fn new_shared(namespace: SharedNamespace, backend: R) -> io::Result<Self> {
        let inner = namespace.clone().owner(|| Inner {
            location: Location::Shared(namespace),
            location_check: None,
            removal_complete: Mutex::new(false),
            backend: RwLock::new(Some(backend)),
            state: StdMutex::new(State::default()),
        })?;
        if inner.state.lock().expect("resource state lock").retired {
            return Err(retired_error());
        }
        Ok(Self { inner })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, io};

    use super::{file_identity, marker, remove_retired, remove_retired_with_probe};

    #[test]
    fn retirement_preserves_live_owner_and_replacement_after_probe() {
        let root = tempfile::tempdir().expect("retirement test directory");
        let path = root.path().join("resource.redb");
        let detached = root.path().join("original.redb");
        let database = redb::Database::create(&path).expect("live database");
        fs::write(marker(&path), file_identity(&path).expect("file identity"))
            .expect("retirement marker");
        assert!(
            remove_retired(&path).is_err(),
            "the live owner holds the lock"
        );
        assert!(path.is_file());
        drop(database);

        let error = remove_retired_with_probe(&path, |path| {
            drop(redb::Database::open(path).map_err(io::Error::other)?);
            fs::rename(path, &detached)?;
            fs::write(path, b"replacement")
        })
        .expect_err("identity must be checked again after the probe");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            fs::read(&path).expect("replacement remains"),
            b"replacement"
        );
        assert!(detached.is_file());
        assert!(marker(&path).is_file());

        fs::rename(detached, &path).expect("restore retired file");
        remove_retired(&path).expect("only the exact retired file is removed");
        assert!(!path.exists());
        assert!(marker(&path).is_file());
        remove_retired(&path).expect("retirement retry is idempotent");
    }
}
