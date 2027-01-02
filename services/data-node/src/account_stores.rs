//! The accounts, the policy and the encrypted issuer keys that a full Node holds.

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use db::Store;
use idp_service::repo::open_signing_database;
use iroh::EndpointId;
use ofdb_kv::{Database as KvDatabase, history::KvHeads};
use ofdb_sql::{Database as SqlDatabase, history::HistoryRevision};
use ofdb_sync::ChangeSubscription;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use crate::copy_release::Held;

/// Issuer keys go first, so a Node that learns a new public key usually has its private key.
pub const ACCOUNT_STORES: [Store; 3] = [Store::SigningKeys, Store::Identity, Store::Policy];

/// The history of every account store. Two Nodes with equal revisions hold the same data.
pub type Revision = [HistoryRevision; ACCOUNT_STORES.len()];

#[derive(Clone)]
pub enum AccountStore {
    Sql(SqlDatabase),
    Kv(Arc<KvDatabase>),
}

/// What this Node knows about the accounts on the other Nodes.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AccountSync {
    /// This Node freed its accounts, and did not receive all of them again yet.
    pub freed: bool,
    /// This Node had the same accounts as another Node once. That Node can be removed later.
    pub received: bool,
    pub peers: BTreeMap<EndpointId, PeerSync>,
}

/// The comparison with one Node. Times are in Unix seconds.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PeerSync {
    pub name: String,
    pub compared: u64,
    pub same: bool,
    pub last_same: Option<u64>,
}

impl AccountSync {
    /// Whether the services can use the accounts of this Node. Only the first Node of a group
    /// starts with empty stores.
    const fn arrived(&self, first: bool) -> bool {
        self.received || (first && !self.freed)
    }

    /// Records a comparison with one Node.
    pub fn compare(&mut self, id: EndpointId, name: &str, same: bool, now: u64) {
        let known = self.peers.get(&id);
        if known.is_some_and(|known| {
            known.same == same
                && known.name == name
                && now.saturating_sub(known.compared) < SAVE_SECONDS
        }) {
            return;
        }
        let last_same = if same {
            self.freed = false;
            self.received = true;
            Some(now)
        } else {
            known.and_then(|known| known.last_same)
        };
        self.peers.insert(
            id,
            PeerSync {
                name: name.to_owned(),
                compared: now,
                same,
                last_same,
            },
        );
    }
}

pub struct AccountStores {
    /// `None` if the process that serves the accounts opened the stores. It always stays full.
    directory: Option<PathBuf>,
    open: Mutex<BTreeMap<&'static str, AccountStore>>,
    changed: watch::Sender<()>,
    /// Whether the services can use the stores of this Node.
    arrived: AtomicBool,
}

const SYNC_FILE: &str = "sync.json";
/// The saved comparison is never older than this while the other Node is connected.
const SAVE_SECONDS: u64 = 60;

impl AccountStores {
    /// Uses stores that the services of this process opened.
    #[must_use]
    pub fn hosted(identity: SqlDatabase, policy: SqlDatabase, signing_keys: KvDatabase) -> Self {
        let stores = [
            (Store::Identity, AccountStore::Sql(identity)),
            (Store::Policy, AccountStore::Sql(policy)),
            (Store::SigningKeys, AccountStore::Kv(Arc::new(signing_keys))),
        ];
        Self {
            directory: None,
            open: Mutex::new(stores.map(|(store, open)| (store.name(), open)).into()),
            changed: watch::channel(()).0,
            arrived: AtomicBool::new(true),
        }
    }

    /// Keeps the stores under the root of a Node. Each file has the layout that the service uses
    /// without a Node, so a stopped deployment moves to a Node with a file copy.
    #[must_use]
    pub fn in_node(root: &Path) -> Self {
        Self {
            directory: Some(root.join("services")),
            open: Mutex::default(),
            changed: watch::channel(()).0,
            arrived: AtomicBool::new(false),
        }
    }

    /// A service must not write to the empty stores of a Node that joined, because it would
    /// create other accounts.
    pub fn set_arrived(&self, first: bool, sync: &AccountSync) {
        let arrived = self.directory.is_none() || sync.arrived(first);
        self.arrived.store(arrived, Ordering::Release);
    }

    pub fn arrived(&self) -> bool {
        self.arrived.load(Ordering::Acquire)
    }

    fn file(&self, store: Store) -> Option<PathBuf> {
        let directory = self.directory.as_ref()?;
        Some(directory.join(store.name()).with_extension("redb"))
    }

    pub fn get(&self, store: Store) -> Option<AccountStore> {
        let open = self.open.lock().expect("account stores are unpoisoned");
        open.get(store.name()).cloned()
    }

    /// Opens the stores. A limited Node opens only what it still holds, to free it.
    ///
    /// # Errors
    /// Returns an error if a store cannot be opened.
    pub fn open(&self, full: bool) -> io::Result<()> {
        let Some(directory) = &self.directory else {
            return Ok(());
        };
        if full {
            fs::create_dir_all(directory)?;
            #[cfg(unix)]
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
        let mut changed = false;
        for store in ACCOUNT_STORES {
            changed |= self.open_store(store, full)?;
        }
        if changed {
            self.changed.send_replace(());
        }
        Ok(())
    }

    fn open_store(&self, store: Store, full: bool) -> io::Result<bool> {
        let file = self.file(store).expect("a Node has a directory");
        let mut open = self.open.lock().expect("account stores are unpoisoned");
        if open.contains_key(store.name()) {
            return Ok(false);
        }
        let freed = retired_marker(&file).try_exists()?;
        if freed {
            remove_retired(store, &file)?;
            if !full {
                return Ok(false);
            }
            // The rule includes the accounts again, so they can arrive again. An older
            // comparison says nothing about the new store.
            self.save_sync(&AccountSync {
                freed: true,
                ..AccountSync::default()
            })?;
            fs::remove_file(retired_marker(&file))?;
        }
        if !full && !file.try_exists()? {
            return Ok(false);
        }
        let opened = if store == Store::SigningKeys {
            AccountStore::Kv(Arc::new(
                open_signing_database(&file).map_err(io::Error::other)?,
            ))
        } else {
            AccountStore::Sql(SqlDatabase::open(&file).map_err(io::Error::other)?)
        };
        open.insert(store.name(), opened);
        drop(open);
        Ok(true)
    }

    /// The stores of which this Node still has a file.
    pub fn held(&self) -> io::Result<Vec<Store>> {
        let mut held = Vec::new();
        for store in ACCOUNT_STORES {
            let exists = self.file(store).map(|file| file.try_exists());
            if exists.transpose()?.unwrap_or(true) {
                held.push(store);
            }
        }
        Ok(held)
    }

    /// Returns `None` if this Node holds no accounts.
    ///
    /// # Errors
    /// Returns an error if a store cannot be read.
    pub async fn revision(&self) -> io::Result<Option<Revision>> {
        let mut revision = Revision::default();
        for (store, slot) in ACCOUNT_STORES.into_iter().zip(&mut revision) {
            *slot = match self.get(store) {
                Some(AccountStore::Sql(database)) => {
                    if store == Store::Identity && is_empty(&database).await? {
                        return Ok(None);
                    }
                    database
                        .history_revision()
                        .await
                        .map_err(io::Error::other)?
                }
                Some(AccountStore::Kv(database)) => {
                    let heads = database.history_heads().await.map_err(io::Error::other)?;
                    let heads = postcard::to_allocvec(&heads).map_err(io::Error::other)?;
                    Sha256::digest(heads).into()
                }
                None => return Ok(None),
            };
        }
        Ok(Some(revision))
    }

    /// Later changes of the open stores, also those from another Node.
    pub fn changes(&self) -> Option<ChangeSubscription> {
        ACCOUNT_STORES
            .into_iter()
            .filter_map(|store| match self.get(store)? {
                AccountStore::Sql(database) => database.sync_changes().ok(),
                AccountStore::Kv(database) => database.sync_changes().ok(),
            })
            .reduce(ChangeSubscription::merge)
    }

    /// Wakes after a store opens or closes.
    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// Settles changes that two Nodes made at the same time.
    ///
    /// # Errors
    /// Returns an error if a store cannot be changed.
    pub async fn settle(&self, store: Store) -> io::Result<()> {
        let Some(AccountStore::Sql(database)) = self.get(store) else {
            return Ok(());
        };
        let settled = if store == Store::Identity {
            database.settle_conflicts(idp_service::ofdb::settle).await
        } else {
            database
                .settle_conflicts(management_service::ofdb::settle)
                .await
        };
        settled.map(drop).map_err(io::Error::other)
    }

    /// Removes one store if its history is still exactly `confirmed`. `permit` runs when nobody
    /// else can write. An interrupted removal continues at the next start.
    ///
    /// # Errors
    /// Returns an error if the store serves a service or cannot be removed.
    pub async fn free<P: Send>(
        &self,
        store: Store,
        confirmed: &Held,
        permit: impl Future<Output = Option<P>> + Send,
    ) -> io::Result<bool> {
        if self.directory.is_none() {
            return Ok(false);
        }
        let removed = match (self.get(store), confirmed) {
            (Some(AccountStore::Sql(database)), Held::Sql(confirmed)) => {
                let Some(_permit) = retire_sql(&database, *confirmed, permit).await? else {
                    return Ok(false);
                };
                database.retire_and_remove().await
            }
            (Some(AccountStore::Kv(database)), Held::Kv(confirmed)) => {
                let Some(_permit) = retire_kv(&database, confirmed, permit).await? else {
                    return Ok(false);
                };
                database.retire_and_remove().await
            }
            _ => return Ok(false),
        };
        // A failed removal continues when the stores open again.
        let mut open = self.open.lock().expect("account stores are unpoisoned");
        open.remove(store.name());
        drop(open);
        self.changed.send_replace(());
        removed?;
        self.forget_sync()?;
        Ok(true)
    }

    /// Records a comparison with other Nodes, so that the operator can read it when Management
    /// does not run.
    ///
    /// # Errors
    /// Returns an error if the file cannot be written.
    pub fn save_sync(&self, sync: &AccountSync) -> io::Result<()> {
        let Some(directory) = &self.directory else {
            return Ok(());
        };
        let temporary = directory.join(SYNC_FILE).with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(sync)?)?;
        fs::rename(temporary, directory.join(SYNC_FILE))
    }

    fn forget_sync(&self) -> io::Result<()> {
        let Some(directory) = &self.directory else {
            return Ok(());
        };
        match fs::remove_file(directory.join(SYNC_FILE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// # Errors
    /// Returns an error if the file is invalid.
    pub fn read_sync(&self) -> io::Result<AccountSync> {
        let Some(directory) = &self.directory else {
            return Ok(AccountSync::default());
        };
        match fs::read(directory.join(SYNC_FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(AccountSync::default()),
            Err(error) => Err(error),
        }
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the exclusive history must last until the store is retired"
)]
async fn retire_sql<P>(
    database: &SqlDatabase,
    confirmed: HistoryRevision,
    permit: impl Future<Output = Option<P>>,
) -> io::Result<Option<P>> {
    let history = database.exclusive_history().await?;
    if history.revision().await.map_err(io::Error::other)? != confirmed {
        return Ok(None);
    }
    let Some(permit) = permit.await else {
        return Ok(None);
    };
    history.retire();
    Ok(Some(permit))
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the exclusive history must last until the store is retired"
)]
async fn retire_kv<P>(
    database: &KvDatabase,
    confirmed: &[KvHeads],
    permit: impl Future<Output = Option<P>>,
) -> io::Result<Option<P>> {
    let history = database.exclusive_history().await?;
    if history.heads().await.map_err(io::Error::other)? != confirmed {
        return Ok(None);
    }
    let Some(permit) = permit.await else {
        return Ok(None);
    };
    history.retire();
    Ok(Some(permit))
}

/// Says for an operator how the accounts of a Node compared with the other Nodes. This reads only
/// a file, so it also works when Management does not run.
///
/// # Errors
/// Returns an error if the record of the Node cannot be read.
pub fn status(root: &Path) -> io::Result<String> {
    let sync = AccountStores::in_node(root).read_sync()?;
    if sync.peers.is_empty() {
        return Ok("No comparison of accounts with another Node.\n".into());
    }
    let now = now();
    let mut text = String::new();
    for (id, peer) in &sync.peers {
        let ago = |time: u64| format!("{} s ago", now.saturating_sub(time));
        let last = match peer.last_same {
            _ if peer.same => "the same accounts and keys".to_owned(),
            Some(time) => format!("other accounts or keys, the same {}", ago(time)),
            None => "other accounts or keys, never the same".to_owned(),
        };
        let compared = ago(peer.compared);
        // A name comes from another Node.
        writeln!(text, "{:?} {id}: {last}. Compared {compared}.", peer.name)
            .expect("a String accepts text");
    }
    Ok(text)
}

fn retired_marker(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".ofdb-retired");
    name.into()
}

fn remove_retired(store: Store, file: &Path) -> io::Result<()> {
    if store == Store::SigningKeys {
        KvDatabase::remove_retired(file)
    } else {
        SqlDatabase::remove_retired(file)
    }
}

/// A store without tables never held accounts.
pub async fn is_empty(database: &SqlDatabase) -> io::Result<bool> {
    let schema = database.client().schema(&[], None).await;
    Ok(schema.map_err(io::Error::other)?.table_names.is_empty())
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests {
    use iroh::SecretKey;

    use super::AccountSync;

    #[test]
    fn accounts_stay_available_after_the_node_that_sent_them_is_removed() {
        let peer = SecretKey::generate().public();
        let mut sync = AccountSync::default();
        assert!(
            sync.arrived(true),
            "the first Node starts with empty stores"
        );
        sync.compare(peer, "Server", false, 1);
        assert!(!sync.arrived(false), "another Node has other accounts");
        sync.compare(peer, "Server", true, 2);
        assert_eq!(sync.peers[&peer].last_same, Some(2));
        sync.compare(peer, "Server", false, 3);
        sync.peers.clear();
        assert!(sync.arrived(false));

        let freed = AccountSync {
            freed: true,
            ..AccountSync::default()
        };
        assert!(!freed.arrived(true), "the stores are empty again");
    }
}
