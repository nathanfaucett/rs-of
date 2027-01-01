#[cfg(feature = "redb")]
use core::fmt;
use core::future::ready;
#[cfg(feature = "redb")]
use std::io;

#[cfg(feature = "redb")]
use btree_redb::{ExclusiveGuard, RedbByteBTree};

use super::{Database, Storage};
use crate::history::{self, Config, Error, KvHeads, KvSnapshot, SyncRole, SyncTransport};
use btree::BTree;
use kv_store::{KvInvalidation, KvStore, decode_document_id};

use crate::history::CandidateValidator;

impl Database {
    /// # Errors
    ///
    /// Returns an error for transport, protocol, validation, pre-apply, or storage failure.
    pub async fn exchange_history_selected<T, Q, U>(
        &self,
        transport: &mut T,
        role: SyncRole,
        config: Config,
        invalidations: &[KvInvalidation],
        check: Q,
    ) -> Result<(), Error<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        self.exchange_history_validated(
            transport,
            role,
            config,
            invalidations,
            check,
            (|| ready(Ok(())), None),
        )
        .await
    }
    /// Exchanges native history with a checked transport.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, protocol, pre-apply, or history failure.
    pub async fn exchange_history<T, Q, U>(
        &self,
        transport: &mut T,
        role: SyncRole,
        config: Config,
        check: Q,
    ) -> Result<(), Error<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        self.exchange_history_selected(transport, role, config, &[KvInvalidation::All], check)
            .await
    }

    /// Exchanges history and optionally validates touched candidates and local bindings before admission and commit.
    /// The apply guard is acquired before each incoming transaction and held through commit.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, protocol, candidate validation, pre-apply, or history failure.
    pub async fn exchange_history_validated<T, Q, U, L, V, G>(
        &self,
        transport: &mut T,
        role: SyncRole,
        config: Config,
        invalidations: &[KvInvalidation],
        check: Q,
        apply: (L, Option<&dyn CandidateValidator>),
    ) -> Result<(), Error<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
        L: FnMut() -> V + platform::MaybeSend,
        V: Future<Output = Result<G, T::Error>> + platform::MaybeSend,
        G: platform::MaybeSend,
    {
        match &self.storage {
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => {
                history::synchronize_selected_validated(
                    store,
                    invalidations,
                    transport,
                    role,
                    config,
                    check,
                    apply,
                )
                .await
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => {
                history::synchronize_selected_validated(
                    store,
                    invalidations,
                    transport,
                    role,
                    config,
                    check,
                    apply,
                )
                .await
            }
            #[cfg(feature = "redb")]
            Storage::Redb(resource) => resource
                .session(async {
                    let store = resource
                        .read()
                        .await
                        .map_err(|error| Error::PreApply(error.to_string()))?;
                    history::synchronize_selected_validated(
                        &*store,
                        invalidations,
                        transport,
                        role,
                        config,
                        check,
                        apply,
                    )
                    .await
                })
                .await
                .map_err(|error| Error::PreApply(error.to_string()))?,
        }
    }
    /// Lists the native heads of every key, including tombstones, in key order.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or summary decoding failure.
    pub async fn history_heads(&self) -> Result<Vec<KvHeads>, crate::Error> {
        match &self.storage {
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => heads(store).await,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => heads(store).await,
            #[cfg(feature = "redb")]
            Storage::Redb(resource) => {
                let store = resource.read().await.map_err(btree::BTreeError::custom)?;
                heads(&*store).await
            }
        }
    }

    /// Returns whether this database already holds every change up to `heads`.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid identity or a storage failure.
    pub async fn contains_history(&self, heads: &[KvHeads]) -> Result<bool, crate::Error> {
        match &self.storage {
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => contains(store, heads).await,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => contains(store, heads).await,
            #[cfg(feature = "redb")]
            Storage::Redb(resource) => {
                let store = resource.read().await.map_err(btree::BTreeError::custom)?;
                contains(&*store, heads).await
            }
        }
    }

    /// Aborts sync sessions, waits for running operations, then excludes all others.
    /// This lets an owner check the history and retire the database as one step.
    ///
    /// # Errors
    ///
    /// Returns an error if the database is retired, hosted or not native.
    #[cfg(feature = "redb")]
    pub async fn exclusive_history(&self) -> io::Result<ExclusiveHistory<'_>> {
        match &self.storage {
            Storage::Redb(resource) => resource.exclusive().await.map(ExclusiveHistory),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a native resource",
            )),
            #[cfg(feature = "in-memory")]
            Storage::Memory(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a native resource",
            )),
        }
    }

    /// Exports the latest snapshot for every key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn export_snapshots(&self) -> Result<Vec<KvSnapshot>, crate::Error> {
        match &self.storage {
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(export(store)).await,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => export(store).await,
            #[cfg(feature = "redb")]
            Storage::Redb(resource) => {
                let guard = resource
                    .read()
                    .await
                    .map_err(|e| crate::Error::from(btree::BTreeError::custom(e)))?;
                let store = &*guard;
                let result = Box::pin(export(store)).await;
                drop(guard);
                result
            }
        }
    }
    /// Imports and reconciles snapshots.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid snapshots, missing history, or storage failure.
    pub async fn import_snapshots(&self, snapshots: Vec<KvSnapshot>) -> Result<(), crate::Error> {
        match &self.storage {
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(import(store, snapshots)).await,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => import(store, snapshots).await,
            #[cfg(feature = "redb")]
            Storage::Redb(resource) => {
                let guard = resource
                    .read()
                    .await
                    .map_err(|e| crate::Error::from(btree::BTreeError::custom(e)))?;
                let store = &*guard;
                let result = Box::pin(import(store, snapshots)).await;
                drop(guard);
                result
            }
        }
    }
}
/// Sole access to a native database, from [`Database::exclusive_history`].
#[cfg(feature = "redb")]
pub struct ExclusiveHistory<'a>(ExclusiveGuard<'a, KvStore<RedbByteBTree>>);

#[cfg(feature = "redb")]
impl fmt::Debug for ExclusiveHistory<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExclusiveHistory").finish_non_exhaustive()
    }
}

#[cfg(feature = "redb")]
impl ExclusiveHistory<'_> {
    /// Reads the heads that no write can change while this access exists.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or summary decoding failure.
    pub async fn heads(&self) -> Result<Vec<KvHeads>, crate::Error> {
        heads(&*self.0).await
    }

    /// Refuses every later operation. `Database::retire_and_remove` then removes the file.
    pub fn retire(self) {
        self.0.retire();
    }
}

async fn heads<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
) -> Result<Vec<KvHeads>, crate::Error> {
    let history = store.read_snapshot().await?.history_heads().await?;
    Ok(history
        .into_iter()
        .map(|(id, heads)| KvHeads { id, heads })
        .collect())
}

async fn contains<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    heads: &[KvHeads],
) -> Result<bool, crate::Error> {
    let read = store.read_snapshot().await?;
    for KvHeads { id, heads } in heads {
        let (key, generation) = decode_document_id(id)?;
        if !read.contains_changes(&key, generation, heads).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn export<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
) -> Result<Vec<KvSnapshot>, crate::Error> {
    let read = store.read_snapshot().await?;
    Ok(read
        .export_snapshots()
        .await?
        .into_iter()
        .map(|(key, payload)| KvSnapshot { key, payload })
        .collect())
}
async fn import<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    snapshots: Vec<KvSnapshot>,
) -> Result<(), crate::Error> {
    let mut tx = store.transaction().await?;
    for snapshot in snapshots {
        if let Err(error) = tx.import_snapshot((snapshot.key, snapshot.payload)).await {
            tx.rollback().await?;
            return Err(error.into());
        }
    }
    tx.commit().await?;
    Ok(())
}
