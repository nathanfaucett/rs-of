// wasm32: browser storage handles are Rc-based, so Arc here is a single-threaded refcount
#![cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, clippy::arc_with_non_send_sync)
)]

use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex, Weak, atomic::AtomicU64},
};

#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

use ofdb_kv::{Client, Database};
#[cfg(not(target_arch = "wasm32"))]
use tokio::sync::OwnedRwLockReadGuard;
use tokio::sync::{Mutex as AsyncMutex, RwLock, RwLockReadGuard, RwLockWriteGuard, watch};

use crate::{Error, content::ContentObject, root::RootObject};

pub struct Storage {
    pub(crate) metadata: Database,
    pub(crate) client: Client,
    pub(crate) content: Arc<dyn ContentObject>,
}

pub struct ManagedCopy {
    retired: watch::Sender<bool>,
    root: RwLock<Box<dyn RootObject>>,
    storage: Arc<RwLock<Option<Storage>>>,
    pub(crate) verified: Mutex<BTreeMap<[u8; 32], [u8; 32]>>,
    pub(crate) execution: Arc<AsyncMutex<()>>,
    /// Commits of this process, for a store without its own revision signal.
    pub(crate) commits: AtomicU64,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) change_epoch: uuid::Uuid,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) content_revision: AtomicU64,
}

type Copies = BTreeMap<String, Weak<ManagedCopy>>;

#[cfg(not(target_arch = "wasm32"))]
static COPIES: OnceLock<Mutex<Copies>> = OnceLock::new();

#[cfg(target_arch = "wasm32")]
thread_local! {
    static COPIES: RefCell<Copies> = const { RefCell::new(BTreeMap::new()) };
}

impl ManagedCopy {
    pub(crate) fn new(root: Box<dyn RootObject>, storage: Option<Storage>) -> Self {
        Self {
            retired: watch::channel(false).0,
            root: RwLock::new(root),
            storage: Arc::new(RwLock::new(storage)),
            verified: Mutex::default(),
            execution: Arc::default(),
            commits: AtomicU64::new(0),
            #[cfg(not(target_arch = "wasm32"))]
            change_epoch: uuid::Uuid::now_v7(),
            #[cfg(not(target_arch = "wasm32"))]
            content_revision: AtomicU64::new(0),
        }
    }

    /// Returns the shared managed copy for `key`, creating it with `build` when absent.
    pub(crate) async fn shared(
        key: String,
        build: impl FnOnce(
            &str,
        )
            -> ofdb_platform::BoxFuture<'static, Result<Box<dyn RootObject>, Error>>,
    ) -> Result<Arc<Self>, Error> {
        if let Some(copy) = registry(|copies| {
            copies.retain(|_, copy| copy.strong_count() != 0);
            copies.get(&key).and_then(Weak::upgrade)
        }) {
            return Ok(copy);
        }
        let root = build(&key).await?;
        let copy = Arc::new(Self::new(root, None));
        Ok(registry(|copies| {
            copies.retain(|_, copy| copy.strong_count() != 0);
            if let Some(existing) = copies.get(&key).and_then(Weak::upgrade) {
                return existing;
            }
            copies.insert(key, Arc::downgrade(&copy));
            copy
        }))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn forget(key: &str, retired: &Arc<Self>) {
        registry(|copies| {
            if copies
                .get(key)
                .is_some_and(|copy| copy.ptr_eq(&Arc::downgrade(retired)))
            {
                copies.remove(key);
            }
        });
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        if *self.retired.borrow() {
            Err(Error::PermissionDenied)
        } else {
            Ok(())
        }
    }

    pub(crate) fn check_available(&self) -> Result<(), Error> {
        self.check()?;
        self.root
            .try_read()
            .map_err(|_error| busy())?
            .check_available()
    }

    pub(crate) fn storage_is_open(&self) -> bool {
        self.storage
            .try_read()
            .is_ok_and(|storage| storage.is_some())
    }

    pub(crate) fn try_root(&self) -> Result<RwLockWriteGuard<'_, Box<dyn RootObject>>, Error> {
        self.root.try_write().map_err(|_error| busy())
    }

    pub(crate) fn try_storage(&self) -> Result<RwLockWriteGuard<'_, Option<Storage>>, Error> {
        self.storage.try_write().map_err(|_error| busy())
    }

    /// Observes the durable retirement record.
    pub(crate) async fn observe_retirement(&self) -> Result<(), Error> {
        if self.root.read().await.retired().await? {
            self.retired.send_replace(true);
        }
        Ok(())
    }

    /// Observes the durable retirement record and fails when the root was retired.
    pub(crate) async fn refresh(&self) -> Result<(), Error> {
        self.observe_retirement().await?;
        self.check()
    }

    pub(crate) async fn admit(&self) -> Result<RwLockReadGuard<'_, Option<Storage>>, Error> {
        let storage = self.wait(self.storage.read()).await?;
        self.check_admitted(storage.as_ref())?;
        Ok(storage)
    }

    /// Admits an operation that outlives this borrow.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) async fn admit_owned(&self) -> Result<OwnedRwLockReadGuard<Option<Storage>>, Error> {
        let storage = self.wait(Arc::clone(&self.storage).read_owned()).await?;
        self.check_admitted(storage.as_ref())?;
        Ok(storage)
    }

    fn check_admitted(&self, storage: Option<&Storage>) -> Result<(), Error> {
        self.check()?;
        if storage.is_none() {
            return Err(Error::PermissionDenied);
        }
        self.check_available()
    }

    pub(crate) fn subscribe_retirement(&self) -> watch::Receiver<bool> {
        self.retired.subscribe()
    }

    async fn retired(&self) {
        let mut receiver = self.retired.subscribe();
        let _ = receiver.wait_for(|retired| *retired).await;
    }

    pub(crate) async fn wait<F: Future>(&self, future: F) -> Result<F::Output, Error> {
        self.check()?;
        tokio::select! {
            biased;
            () = self.retired() => Err(Error::PermissionDenied),
            output = future => Ok(output),
        }
    }

    /// Refuses every later operation of this process, without removing data.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refuse(&self) {
        self.retired.send_replace(true);
    }

    pub(crate) async fn remove(&self) -> Result<(), Error> {
        self.root.read().await.retire().await?;
        self.retired.send_replace(true);
        *self.storage.write().await = None;
        self.root.write().await.remove().await
    }
}

fn busy() -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::WouldBlock,
        "filesystem is busy",
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn registry<R>(apply: impl FnOnce(&mut Copies) -> R) -> R {
    let mut copies = COPIES
        .get_or_init(Mutex::default)
        .lock()
        .expect("copy registry lock");
    apply(&mut copies)
}

#[cfg(target_arch = "wasm32")]
fn registry<R>(apply: impl FnOnce(&mut Copies) -> R) -> R {
    COPIES.with(|copies| apply(&mut copies.borrow_mut()))
}
