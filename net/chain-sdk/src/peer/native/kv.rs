use std::collections::{BTreeMap, btree_map::Entry};
use std::future::ready;
use std::io;
use std::sync::{Arc, Mutex};

use iroh::EndpointAddr;
use ofdb_kv::{Database, SyncConfig, SyncRole, SyncTransport, history::VERSION};
use ofdb_sql::SyncRole as AdmissionRole;
use tokio::sync::{Semaphore, watch};
use uuid::Uuid;

use super::{NativeChainError, NativeChainPeer, NativeChainTrust, Protocol, Wire};
use crate::admission::{authenticate, verifying_key};
use crate::{ChainError, SyncTransport as ChainFrames};

pub const ALPN: &[u8] = b"of-chain/direct-kv/1";
pub const MAX_SESSION_BYTES: usize = 256 * 1024 * 1024;
const ATTACHMENT: &[u8] = b"of-chain/kv\x01";

pub fn max_frame() -> usize {
    SyncConfig::default().max_frame_bytes
}

#[derive(Default)]
pub struct KvStores(BTreeMap<Uuid, Store>);

type Open = Box<dyn Fn() -> Result<Database, ofdb_kv::Error> + Send + Sync>;

struct Store {
    database: Mutex<Option<Arc<Database>>>,
    open: Option<Open>,
    session: Semaphore,
}

impl NativeChainTrust {
    /// Registers a KV database ID in this trust's exact Chain and application
    /// namespace using the canonical KV history version.
    ///
    /// # Errors
    /// Rejects a duplicate KV ID or a nil ID.
    pub fn register_kv(&mut self, id: Uuid, database: Database) -> Result<(), ChainError> {
        self.insert_kv(id, Some(database), None)
    }

    /// Allows introduction of this exact KV ID. The application supplies its
    /// local policy and persistence opener; no remote path is used. Called only
    /// after mutual admission and exact attachment checks. `open` must return
    /// promptly and may be tried again if it fails.
    ///
    /// # Errors
    /// Rejects a duplicate KV ID or a nil ID.
    pub fn allow_kv(
        &mut self,
        id: Uuid,
        open: impl Fn() -> Result<Database, ofdb_kv::Error> + Send + Sync + 'static,
    ) -> Result<(), ChainError> {
        self.insert_kv(id, None, Some(Box::new(open)))
    }

    /// Gets the registered database or an introduced database once opened.
    ///
    /// # Panics
    /// Panics if the internal store lock is poisoned.
    #[must_use]
    pub fn kv_database(&self, id: Uuid) -> Option<Arc<Database>> {
        self.kv
            .0
            .get(&id)?
            .database
            .lock()
            .expect("KV store lock")
            .clone()
    }

    fn insert_kv(
        &mut self,
        id: Uuid,
        database: Option<Database>,
        open: Option<Open>,
    ) -> Result<(), ChainError> {
        if id.is_nil() {
            return Err(ChainError::InvalidRegistration);
        }
        let Entry::Vacant(slot) = self.kv.0.entry(id) else {
            return Err(ChainError::InvalidRegistration);
        };
        slot.insert(Store {
            database: Mutex::new(database.map(Arc::new)),
            open,
            session: Semaphore::new(1),
        });
        Ok(())
    }

    /// Exchanges KV history after native transport admission.
    ///
    /// # Errors
    /// Rejects invalid attachment, missing stores, overlapping exchanges, and failed history.
    ///
    /// # Panics
    /// Panics if the internal store lock is poisoned.
    pub async fn exchange_kv(
        &self,
        key: [u8; 32],
        requested: Option<Uuid>,
        wire: &mut Wire,
        approval: watch::Receiver<()>,
    ) -> Result<(), ChainError> {
        let (role, history_role) = if requested.is_some() {
            (AdmissionRole::Initiator, SyncRole::Initiator)
        } else {
            (AdmissionRole::Responder, SyncRole::Responder)
        };
        let remote = verifying_key(key)?;
        authenticate(
            wire,
            role,
            self.peer.chain,
            &self.peer.protocol,
            &self.peer.key,
            &remote,
        )
        .await?;
        let id = match requested {
            Some(id) => id,
            None => parse_attachment(
                &ChainFrames::receive(wire)
                    .await
                    .map_err(|_error| ChainError::Denied)?,
            )?,
        };
        let store = self.kv.0.get(&id).ok_or(ChainError::Denied)?;
        let _gate = store
            .session
            .try_acquire()
            .map_err(|_error| ChainError::Busy)?;
        let attach = attachment(id);
        if requested.is_some() {
            ChainFrames::send(wire, attach.clone())
                .await
                .map_err(|_error| ChainError::Denied)?;
            if ChainFrames::receive(wire)
                .await
                .map_err(|_error| ChainError::Denied)?
                != attach
            {
                return Err(ChainError::Denied);
            }
        }
        let check = || {
            approval
                .has_changed()
                .map(|_| ())
                .map_err(|_error| ChainError::Denied)
        };
        check()?;
        let database = if let Some(database) = self.kv_database(id) {
            database
        } else {
            let open = store.open.as_ref().ok_or(ChainError::Denied)?;
            let database = Arc::new(open().map_err(|_error| ChainError::ExchangeFailed)?);
            check()?;
            *store.database.lock().expect("KV store lock") = Some(Arc::clone(&database));
            database
        };
        if requested.is_none() {
            ChainFrames::send(wire, attach)
                .await
                .map_err(|_error| ChainError::Denied)?;
        }
        Box::pin(
            database.exchange_history(wire, history_role, SyncConfig::default(), || {
                ready(check().map_err(|error| error.to_string()))
            }),
        )
        .await
        .map_err(|_error| ChainError::ExchangeFailed)
    }
}

impl NativeChainPeer {
    /// Reconciles the exact KV store with a mutually approved Endpoint. Only the
    /// lower Endpoint key can start the exchange.
    ///
    /// # Errors
    /// Fails on admission, transport, conflicting work, or KV history errors.
    pub async fn synchronize_kv(
        &self,
        remote: EndpointAddr,
        id: Uuid,
    ) -> Result<(), NativeChainError> {
        if !self.trust.kv.0.contains_key(&id) {
            return Err(ChainError::Denied.into());
        }
        self.synchronize_protocol(remote, id, Protocol::Kv).await
    }
}

fn attachment(id: Uuid) -> Vec<u8> {
    let mut frame = ATTACHMENT.to_vec();
    frame.push(VERSION);
    frame.extend_from_slice(id.as_bytes());
    frame
}

fn parse_attachment(frame: &[u8]) -> Result<Uuid, ChainError> {
    let Some((&VERSION, id)) = frame.strip_prefix(ATTACHMENT).and_then(<[u8]>::split_first) else {
        return Err(ChainError::Denied);
    };
    Uuid::from_slice(id).map_err(|_error| ChainError::Denied)
}

impl SyncTransport for Wire {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
        ChainFrames::send(self, frame).await
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        ChainFrames::receive(self).await
    }
}
