#[cfg(any(
    feature = "redb",
    feature = "sync",
    all(
        feature = "server",
        feature = "indexeddb",
        target_arch = "wasm32",
        target_os = "unknown"
    )
))]
use std::io;
#[cfg(feature = "redb")]
use std::path::Path;
#[cfg(all(feature = "server", unix))]
use std::path::PathBuf;
#[cfg(feature = "redb")]
use std::sync::Arc;
#[cfg(feature = "server")]
use std::{error::Error as StdError, net::SocketAddr};

#[cfg(feature = "redb")]
use btree_redb::{
    Bytes, NativeResource, RedbByteBTree, SharedHost, internal, open_unretired,
    remove_retired as remove_native_retired, table_definition,
};

use btree::BTree;
#[cfg(feature = "in-memory")]
use btree::InMemoryBTree;
use kv_store::KvStore;
#[cfg(all(feature = "server", feature = "redb"))]
use tokio::net::TcpListener;
#[cfg(feature = "sync")]
use uuid::Uuid;

use value::Value;

use crate::Error;

#[derive(Clone, Debug)]
pub enum Storage {
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    IndexedDb(KvStore<btree_indexeddb::ByteBTree>),
    #[cfg(feature = "in-memory")]
    Memory(KvStore<InMemoryBTree<Vec<u8>, Vec<u8>>>),
    #[cfg(feature = "redb")]
    Redb(NativeResource<KvStore<RedbByteBTree>>),
}

#[derive(Debug)]
pub struct Database {
    pub(super) storage: Storage,
    #[cfg(feature = "sync")]
    change_epoch: Uuid,
    #[cfg(feature = "sync")]
    changes: Option<(String, btree::ChangeSignal)>,
}

impl Database {
    /// Decodes physical commits for this KV table into logical keys and Generations.
    #[cfg(feature = "sync")]
    #[must_use]
    pub fn committed_invalidations(
        &self,
        work: &btree::ChangeWork,
    ) -> Vec<kv_store::KvInvalidation> {
        self.changes.as_ref().map_or_else(
            || vec![kv_store::KvInvalidation::All],
            |(table, _)| kv_store::committed_invalidations(table, work),
        )
    }
    /// Shared hosts permanently fence and remove only the selected namespace, never the host file.
    /// Dedicated files permanently fence issued handles and opens, drain admitted operations,
    /// cancels sessions, rolls back idle transactions, then removes this dedicated file.
    /// Native hosting is not managed: an owner that attempted native hosting returns Unsupported.
    /// Unix-only; callers must exclusively own the pathname and marker namespace.
    /// The permanent `.ofdb-retired` marker is retained, including after success.
    #[cfg(feature = "redb")]
    /// Retires this resource and removes its owned persistence.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported storage or failed retirement and cleanup.
    #[cfg(feature = "redb")]
    pub async fn retire_and_remove(&self) -> io::Result<()> {
        let result = match &self.storage {
            Storage::Redb(resource) => resource.retire_and_remove().await,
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
        };
        #[cfg(feature = "sync")]
        if result.is_ok()
            && let Some((_, signal)) = &self.changes
        {
            signal.close();
        }
        result
    }

    /// Resumes cleanup of a permanently retired file, refusing live native owners.
    #[cfg(feature = "redb")]
    /// Removes a permanently retired database file when no live owner holds it.
    ///
    /// # Errors
    ///
    /// Returns an error for a live owner, identity mismatch, or cleanup failure.
    #[cfg(feature = "redb")]
    pub fn remove_retired(path: impl AsRef<Path>) -> io::Result<()> {
        remove_native_retired(path)
    }

    /// Creates an owned query-only handle that shares this database's storage.
    /// The client remains usable after this handle is dropped.
    #[must_use]
    pub fn client(&self) -> crate::Client {
        crate::Client::embedded(self.clone_shared())
    }

    /// Creates the sync-owned lifecycle for committed changes, including remote apply.
    /// `ChangeSubscription::events` returns a stream of committed changes.
    /// Merge with a SQL subscription to reconcile both stores in one callback.
    /// Dropping the stream cancels its in-flight work. Returns Unsupported for memory.
    /// `IndexedDB` subscriptions observe durable commits in the same WASM runtime.
    /// A hint from another tab or worker requests a fresh, broad comparison.
    #[cfg(feature = "sync")]
    /// Subscribes to committed changes for synchronization.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot retain committed changes.
    #[cfg(feature = "sync")]
    pub fn sync_changes(&self) -> io::Result<sync::ChangeSubscription> {
        self.changes
            .as_ref()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "committed changes require a persistent database",
                )
            })
            .map(|(_, signal)| signal.subscribe().into())
    }

    /// Checks the durable `IndexedDB` revision before a caller captures selected work.
    ///
    /// # Errors
    ///
    /// Returns an error if the `IndexedDB` revision cannot be read.
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    pub async fn refresh_commit_hints(&self) -> Result<(), Error> {
        if let Storage::IndexedDb(store) = &self.storage {
            store.backend().database().refresh_commit_hints().await?;
        }
        Ok(())
    }

    /// Returns the current committed storage revision without reading history.
    #[cfg(feature = "sync")]
    #[must_use]
    pub fn change_revision(&self) -> Option<u64> {
        self.changes.as_ref().map(|(_, signal)| signal.revision())
    }

    /// Returns an opaque process-local watermark for this KV database.
    #[cfg(feature = "sync")]
    #[must_use]
    pub fn change_watermark(&self) -> Option<String> {
        self.change_revision()
            .map(|rev| format!("{}:{rev}", self.change_epoch))
    }

    pub(crate) fn clone_shared(&self) -> Self {
        Self {
            storage: self.storage.clone(),
            #[cfg(feature = "sync")]
            change_epoch: self.change_epoch,
            #[cfg(feature = "sync")]
            changes: self.changes.clone(),
        }
    }

    /// Opens durable browser KV storage; never falls back to memory.
    /// Operations read bounded pages at a pinned revision. Stale transactions
    /// fail with Conflict. Issued commits
    /// remain observed after cancellation; timeout does not prove rollback.
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    /// Opens durable IndexedDB storage.
    ///
    /// # Errors
    ///
    /// Returns an error when browser storage cannot be opened or initialized.
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    pub async fn open_indexeddb(name: &str) -> Result<Self, Error> {
        let database = btree_indexeddb::Database::open(name, "kv").await?;
        #[cfg(feature = "sync")]
        let changes = Some(("ofdb-kv".into(), database.change_signal()));
        let tree = btree_indexeddb::ByteBTree::new(database, "ofdb-kv")
            .with_invalidation_filter(kv_store::tracks_commit_key);
        let store = KvStore::new(tree, uuid_timestamp);
        Ok(Self {
            storage: Storage::IndexedDb(store),
            #[cfg(feature = "sync")]
            change_epoch: Uuid::now_v7(),
            #[cfg(feature = "sync")]
            changes,
        })
    }

    #[cfg(feature = "in-memory")]
    pub fn in_memory() -> Self {
        let store = KvStore::new(InMemoryBTree::new(), uuid_timestamp);
        Self {
            storage: Storage::Memory(store),
            #[cfg(feature = "sync")]
            change_epoch: Uuid::now_v7(),
            #[cfg(feature = "sync")]
            changes: None,
        }
    }

    /// Opens an isolated KV store in a shared host. Retirement never removes the host file.
    #[cfg(feature = "redb")]
    /// Opens an isolated KV namespace in a shared host.
    ///
    /// # Errors
    ///
    /// Returns an error for namespace validation or resource initialization failure.
    #[cfg(feature = "redb")]
    pub fn open_shared(host: &SharedHost, name: &str) -> Result<Self, Error> {
        let namespace = internal::namespace(host, &format!("kv:{name}"))
            .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
        #[cfg(feature = "sync")]
        let table = namespace.table("kv");
        let tree = namespace
            .tree("kv")
            .with_invalidation_filter(kv_store::tracks_commit_key);
        let store = KvStore::new(tree, uuid_timestamp);
        let resource = NativeResource::new_shared(namespace, store)
            .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
        #[cfg(feature = "sync")]
        let changes = Some((
            table,
            resource.inspect(|store| store.backend().change_signal())?,
        ));
        Ok(Self {
            storage: Storage::Redb(resource),
            #[cfg(feature = "sync")]
            change_epoch: Uuid::now_v7(),
            #[cfg(feature = "sync")]
            changes,
        })
    }

    /// Opens a durable KV database.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid storage, schema incompatibility, or resource initialization.
    #[cfg(feature = "redb")]
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_with_table(path, "ofdb-kv")
    }

    /// Opens an existing durable KV database without creating a file or table.
    ///
    /// # Errors
    ///
    /// Returns an error if the database is missing, retired, or invalid.
    #[cfg(feature = "redb")]
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_native(path.as_ref(), "ofdb-kv", false)
    }

    /// Opens a durable KV database with a specific table name. An empty file is a new database.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid storage, schema incompatibility, or resource initialization.
    #[cfg(feature = "redb")]
    pub fn open_with_table(path: impl AsRef<Path>, table: impl AsRef<str>) -> Result<Self, Error> {
        let path = path.as_ref();
        let create = path.metadata().map_or(true, |file| file.len() == 0);
        Self::open_native(path, table.as_ref(), create)
    }

    /// Opens an existing durable KV database with a specific table without creating it.
    ///
    /// # Errors
    ///
    /// Returns an error if the database or table is missing, retired, or incompatible.
    #[cfg(feature = "redb")]
    pub fn open_existing_with_table(
        path: impl AsRef<Path>,
        table: impl AsRef<str>,
    ) -> Result<Self, Error> {
        Self::open_native(path.as_ref(), table.as_ref(), false)
    }

    #[cfg(feature = "redb")]
    #[allow(
        clippy::map_err_ignore,
        reason = "an incompatible existing table has one stable schema error"
    )]
    fn open_native(path: &Path, table: &str, create: bool) -> Result<Self, Error> {
        let db = open_unretired(path, create)
            .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
        let definition = table_definition::<Bytes, Vec<u8>>(table);
        if create {
            let transaction = db
                .begin_write()
                .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
            transaction
                .open_table(definition)
                .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
            transaction
                .commit()
                .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
        } else {
            use redb::ReadableDatabase;

            let transaction = db
                .begin_read()
                .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
            transaction
                .open_table(definition)
                .map_err(|_| Error::Storage {
                    kind: crate::ErrorKind::Storage,
                    message: "unsupported metadata store schema".into(),
                })?;
        }
        let tree = RedbByteBTree::new(Arc::new(db), table.to_string())
            .with_invalidation_filter(kv_store::tracks_commit_key);
        #[cfg(feature = "sync")]
        let changes = Some((table.to_owned(), tree.change_signal()));
        let store = KvStore::new(tree, uuid_timestamp);
        Ok(Self {
            storage: Storage::Redb(
                NativeResource::new(path, store)
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?,
            ),
            #[cfg(feature = "sync")]
            change_epoch: Uuid::now_v7(),
            #[cfg(feature = "sync")]
            changes,
        })
    }

    #[allow(
        clippy::implicit_clone,
        reason = "explicit conversion from &str to String"
    )]
    pub(crate) async fn query_get(&self, key: &str) -> Result<Option<Value>, Error> {
        let now = current_time_millis();
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => {
                Ok(retry_read(async || store.read_key(key, now).await).await?)
            }
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(read_get(store, key, now)).await,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store
                    .read()
                    .await
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
                Box::pin(read_get(&*store, key, now)).await
            }
        }
    }

    /// Reads the latest Generation, including a Tombstone.
    /// # Errors
    /// Returns an error if the summary cannot be read.
    #[cfg(feature = "sync")]
    pub async fn generation(&self, key: &str) -> Result<Option<Uuid>, Error> {
        Ok(match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => retry_read(async || store.generation(key).await).await?,
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(store.generation(key)).await?,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store.read().await.map_err(btree::BTreeError::custom)?;
                Box::pin(store.generation(key)).await?
            }
        })
    }

    /// Reads a page of local keys, in ascending order, including tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn read_page(
        &self,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, Option<Value>)>, Error> {
        let now = current_time_millis();
        Ok(match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => {
                retry_read(async || store.read_page(after, limit, now).await).await?
            }
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(store.read_page(after, limit, now)).await?,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store.read().await.map_err(btree::BTreeError::custom)?;
                Box::pin(store.read_page(after, limit, now)).await?
            }
        })
    }

    /// Reads one page inside inclusive lower and exclusive upper key bounds.
    /// # Errors
    /// Returns an error for storage or document decoding failure.
    pub async fn read_range_page(
        &self,
        lower: &str,
        upper: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, Option<Value>)>, Error> {
        let now = current_time_millis();
        Ok(match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => {
                retry_read(async || store.read_range_page(lower, upper, limit, now).await).await?
            }
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => {
                Box::pin(store.read_range_page(lower, upper, limit, now)).await?
            }
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store.read().await.map_err(btree::BTreeError::custom)?;
                Box::pin(store.read_range_page(lower, upper, limit, now)).await?
            }
        })
    }

    pub(crate) async fn query_set(
        &self,
        key: &str,
        value: Value,
        expires_at: Option<i64>,
    ) -> Result<(), Error> {
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => write_set(store, key, value, expires_at).await,
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(write_set(store, key, value, expires_at)).await,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store
                    .read()
                    .await
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
                Box::pin(write_set(&*store, key, value, expires_at)).await
            }
        }
    }

    pub(crate) async fn query_delete(&self, key: &str) -> Result<(), Error> {
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => write_delete(store, key).await,
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(write_delete(store, key)).await,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store
                    .read()
                    .await
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
                Box::pin(write_delete(&*store, key)).await
            }
        }
    }

    pub(crate) async fn query_scan(
        &self,
        start: &str,
        end: &str,
    ) -> Result<Vec<(String, Value)>, Error> {
        let now = current_time_millis();
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => Ok(retry_read(async || {
                store
                    .read_snapshot()
                    .await?
                    .scan(start.to_owned()..end.to_owned(), now)
                    .await
            })
            .await?),
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(read_scan(store, start, end, now)).await,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store
                    .read()
                    .await
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
                Box::pin(read_scan(&*store, start, end, now)).await
            }
        }
    }

    pub(crate) async fn query_scan_prefix(
        &self,
        prefix: &str,
    ) -> Result<Vec<(String, Value)>, Error> {
        let now = current_time_millis();
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => {
                Ok(
                    retry_read(async || {
                        store.read_snapshot().await?.scan_prefix(prefix, now).await
                    })
                    .await?,
                )
            }
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(read_prefix(store, prefix, now)).await,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store
                    .read()
                    .await
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
                Box::pin(read_prefix(&*store, prefix, now)).await
            }
        }
    }

    pub(crate) async fn query_scan_all(&self) -> Result<Vec<(String, Value)>, Error> {
        let now = current_time_millis();
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(store) => {
                Ok(retry_read(async || store.read_snapshot().await?.scan_all(now).await).await?)
            }
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Box::pin(read_all(store, now)).await,
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                let store = store
                    .read()
                    .await
                    .map_err(|error| Error::from(btree::BTreeError::custom(error)))?;
                Box::pin(read_all(&*store, now)).await
            }
        }
    }

    /// Returns the KV service for a listener that hosts several stores.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsupported backend or a retired database.
    #[cfg(feature = "server")]
    pub async fn service_routes(&self) -> io::Result<crate::Routes> {
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(_) => Err(io::ErrorKind::Unsupported.into()),
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => Ok(kv_server::KvService::new(store.clone()).into_routes()),
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                store
                    .hosting(async {
                        let store = store.hosting_backend().await?.clone();
                        Ok(kv_server::KvService::new(store).into_routes())
                    })
                    .await?
            }
        }
    }

    #[cfg(feature = "server")]
    /// Serves KV requests over TCP until shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error for listener setup, transport, or hosting failure.
    #[cfg(feature = "server")]
    pub async fn serve_tcp(
        &self,
        address: SocketAddr,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        self.serve_tcp_with_tls(address, None, shutdown).await
    }

    #[cfg(feature = "server")]
    /// Serves KV requests over TCP with optional TLS.
    ///
    /// # Errors
    ///
    /// Returns an error for TLS configuration, listener setup, transport, or hosting failure.
    #[cfg(feature = "server")]
    pub async fn serve_tcp_with_tls(
        &self,
        address: SocketAddr,
        identity: Option<(Vec<u8>, Vec<u8>)>,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        self.serve_tcp_with_client_ca(address, identity, None, shutdown)
            .await
    }

    #[cfg(feature = "server")]
    /// Serves KV requests over TCP with optional TLS and client CA validation.
    ///
    /// # Errors
    ///
    /// Returns an error for TLS configuration, listener setup, transport, or hosting failure.
    #[cfg(feature = "server")]
    pub async fn serve_tcp_with_client_ca(
        &self,
        address: SocketAddr,
        identity: Option<(Vec<u8>, Vec<u8>)>,
        client_ca: Option<Vec<u8>>,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        match &self.storage {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Storage::IndexedDb(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native hosting is unavailable for IndexedDB",
            )
            .into()),
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => {
                let server = kv_server::Server::tcp(address, store.clone());
                let server = match identity {
                    Some((certificate, private_key)) => {
                        server.tls_identity(certificate, private_key)
                    }
                    None => server,
                };
                let server = match client_ca.clone() {
                    Some(certificate) => server.tls_client_ca(certificate),
                    None => server,
                };
                server.serve(shutdown).await
            }
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                store
                    .hosting(async {
                        let store = store.hosting_backend().await?;
                        let server = kv_server::Server::tcp(address, store.clone());
                        let server = match identity {
                            Some((certificate, private_key)) => {
                                server.tls_identity(certificate, private_key)
                            }
                            None => server,
                        };
                        let server = match client_ca {
                            Some(certificate) => server.tls_client_ca(certificate),
                            None => server,
                        };
                        drop(store);
                        server.serve(shutdown).await
                    })
                    .await?
            }
        }
    }

    /// Serves the Redis RESP2 subset for a redb database on a loopback TCP address.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsupported backend, a non-loopback address, listener failure,
    /// or hosting failure.
    #[cfg(all(feature = "server", feature = "redb"))]
    pub async fn serve_redis(
        &self,
        address: SocketAddr,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        const MAX_READ_ENTRIES: usize = 1024;
        const MAX_READ_BYTES: usize = 8 * 1024 * 1024;

        if !address.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Redis requires a loopback address",
            )
            .into());
        }
        #[allow(
            clippy::manual_let_else,
            reason = "the match is exhaustive with either one or multiple backends"
        )]
        let store = match &self.storage {
            Storage::Redb(store) => store,
            #[cfg(any(
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            ))]
            _ => {
                return Err(
                    io::Error::new(io::ErrorKind::Unsupported, "Redis requires redb").into(),
                );
            }
        };
        let listener = TcpListener::bind(address).await?;
        store
            .hosting(async {
                let backend = store.hosting_backend().await?;
                let serving = kv_server::serve_redis(
                    listener,
                    backend.clone(),
                    |tx| tx.set_read_limits(MAX_READ_ENTRIES, MAX_READ_BYTES),
                    shutdown,
                );
                drop(backend);
                serving.await.map_err(Into::into)
            })
            .await?
    }

    #[cfg(all(feature = "server", unix))]
    /// Serves KV requests over a Unix socket until shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error for listener setup, transport, or hosting failure.
    #[cfg(all(feature = "server", unix))]
    pub async fn serve_unix(
        &self,
        path: impl Into<PathBuf> + Send,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        match &self.storage {
            #[cfg(feature = "in-memory")]
            Storage::Memory(store) => {
                kv_server::Server::unix(path, store.clone())
                    .serve(shutdown)
                    .await
            }
            #[cfg(feature = "redb")]
            Storage::Redb(store) => {
                store
                    .hosting(async {
                        let store = store.hosting_backend().await?;
                        kv_server::Server::unix(path, store.clone())
                            .serve(shutdown)
                            .await
                    })
                    .await?
            }
        }
    }
}

/// Repeats a read whose IndexedDB snapshot a concurrent commit invalidated. Any commit
/// in the database does so, also one for another key.
#[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
async fn retry_read<T>(read: impl AsyncFn() -> btree::BTreeResult<T>) -> btree::BTreeResult<T> {
    const ATTEMPTS: usize = 32;
    for _ in 1..ATTEMPTS {
        match read().await {
            Err(btree::BTreeError::Conflict) => {}
            result => return result,
        }
    }
    read().await
}

async fn read_get<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    key: &str,
    now: i64,
) -> Result<Option<Value>, Error> {
    Ok(store.read_key(key, now).await?)
}

async fn write_set<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    key: &str,
    value: Value,
    expires_at: Option<i64>,
) -> Result<(), Error> {
    let mut transaction = store.transaction().await?;
    transaction.set(key, value, expires_at).await?;
    transaction.commit().await?;
    Ok(())
}

async fn write_delete<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    key: &str,
) -> Result<(), Error> {
    let mut transaction = store.transaction().await?;
    transaction.delete(key).await?;
    transaction.commit().await?;
    Ok(())
}

async fn read_scan<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    start: &str,
    end: &str,
    now: i64,
) -> Result<Vec<(String, Value)>, Error> {
    Ok(store
        .read_snapshot()
        .await?
        .scan(start.to_owned()..end.to_owned(), now)
        .await?)
}

async fn read_prefix<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    prefix: &str,
    now: i64,
) -> Result<Vec<(String, Value)>, Error> {
    Ok(store
        .read_snapshot()
        .await?
        .scan_prefix(prefix, now)
        .await?)
}

async fn read_all<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    now: i64,
) -> Result<Vec<(String, Value)>, Error> {
    Ok(store.read_snapshot().await?.scan_all(now).await?)
}

fn uuid_timestamp() -> uuid::Timestamp {
    uuid::Timestamp::now(uuid::NoContext)
}

fn current_time_millis() -> i64 {
    platform::unix_millis()
}

#[cfg(all(test, feature = "in-memory"))]
mod tests {
    use futures::executor::block_on;
    use value::Value;

    use super::Database;

    #[test]
    fn facade_preserves_expiry_and_scan_contract() {
        block_on(async {
            let database = Database::in_memory();
            let client = database.client();
            Box::pin(client.set("a", Value::Blob(vec![1]), Some(0)))
                .await
                .expect("set expired value");
            assert_eq!(
                Box::pin(client.get("a")).await.expect("read expired value"),
                None
            );
            Box::pin(client.set("a", Value::Blob(vec![1]), None))
                .await
                .expect("clear expiry");
            Box::pin(client.set("ab", Value::Blob(vec![2]), None))
                .await
                .expect("set second value");
            assert_eq!(
                Box::pin(client.scan("a", "ab"))
                    .await
                    .expect("exclusive range"),
                vec![("a".into(), Value::Blob(vec![1]))]
            );
            assert_eq!(
                Box::pin(client.scan_prefix(""))
                    .await
                    .expect("empty prefix matches all")
                    .len(),
                2
            );
            Box::pin(client.delete("missing"))
                .await
                .expect("delete missing key");
        });
    }
}

#[cfg(feature = "sync")]
#[path = "kv_history.rs"]
mod kv_history;
#[cfg(all(feature = "sync", feature = "redb"))]
pub use kv_history::ExclusiveHistory;
