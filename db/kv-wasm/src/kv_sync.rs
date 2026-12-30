use core::{cell::Cell, future::ready};
use std::{
    collections::{BTreeSet, VecDeque},
    rc::{Rc, Weak},
};

use futures_util::future::{Either, select};
use ofdb_kv::{
    ChangeSubscription, ChangeWork, Database, KvInvalidation, SyncConfig, SyncError, SyncRole,
    SyncTransport, history::Rejection,
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::error::{facade_error, js_error};
use crate::frame::{FrameError, check_active, receive_bytes, send_bytes};

#[wasm_bindgen(typescript_custom_section)]
const KV_TRANSPORT: &str = r#"
export interface KvSyncTransport {
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "KvSyncTransport")]
    pub type KvSyncTransport;
}

#[wasm_bindgen]
#[derive(Clone, Copy)]
pub enum KvSyncRole {
    Initiator,
    Responder,
}

fn require_active(can_apply: &js_sys::Function) -> Result<(), String> {
    check_active(can_apply)
        .then_some(())
        .ok_or_else(|| "KV synchronization cancelled".into())
}

struct Channel<'a> {
    transport: &'a KvSyncTransport,
    can_apply: &'a js_sys::Function,
    max_bytes: usize,
}

impl SyncTransport for Channel<'_> {
    type Error = FrameError;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
        require_active(self.can_apply)?;
        send_bytes(self.transport.as_ref(), &frame)
            .await
            .map_err(Into::into)
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        require_active(self.can_apply)?;
        let frame = receive_bytes(self.transport.as_ref(), "KV", self.max_bytes).await?;
        require_active(self.can_apply)?;
        Ok(frame)
    }
}

pub async fn exchange_history(
    database: &Database,
    transport: &KvSyncTransport,
    role: KvSyncRole,
    can_apply: &js_sys::Function,
    invalidations: &[KvInvalidation],
) -> Result<(), JsValue> {
    let config = SyncConfig::default();
    let mut channel = Channel {
        transport,
        can_apply,
        max_bytes: config.max_frame_bytes,
    };
    let role = match role {
        KvSyncRole::Initiator => SyncRole::Initiator,
        KvSyncRole::Responder => SyncRole::Responder,
    };
    database
        .exchange_history_selected(&mut channel, role, config, invalidations, || {
            ready(require_active(can_apply))
        })
        .await
        .map_err(|error| {
            let kind = match &error {
                SyncError::PreApply(_) => "rejected",
                SyncError::Transport(error) | SyncError::BatchRejected(error) => error.kind,
                SyncError::Codec(_) | SyncError::InvalidFrame | SyncError::UnexpectedMessage => {
                    "protocol"
                }
                SyncError::FrameTooLarge
                | SyncError::Capacity { .. }
                | SyncError::SessionTooLarge { .. }
                | SyncError::Rejected(Rejection::Capacity) => "limit-exceeded",
                SyncError::Validation(_) | SyncError::Rejected(Rejection::Validation) => {
                    "validation"
                }
                SyncError::Rejected(Rejection::Access) => "rejected",
                SyncError::Interrupted | SyncError::Rejected(Rejection::Interrupted) => "transport",
                SyncError::Rejected(Rejection::Protocol) => "protocol",
                SyncError::Rejected(Rejection::Storage) => "storage",
                SyncError::Storage(_) => "storage",
            };
            js_error(kind, &error.to_string())
        })
}

/// A reread hint. A missing key requests a broad reread.
#[wasm_bindgen]
pub struct JsChangeEvent {
    key: Option<String>,
}

#[wasm_bindgen]
impl JsChangeEvent {
    #[wasm_bindgen(getter)]
    pub fn key(&self) -> Option<String> {
        self.key.clone()
    }
}

/// The captured work and acknowledgement watermark for one peer.
#[wasm_bindgen]
pub struct KvSyncWork {
    database: Weak<Database>,
    checkpoint: ChangeWork,
    invalidations: Vec<KvInvalidation>,
    completed: Cell<bool>,
}

impl KvSyncWork {
    pub(crate) async fn exchange(
        &self,
        database: &Rc<Database>,
        transport: &KvSyncTransport,
        role: KvSyncRole,
        can_apply: &js_sys::Function,
    ) -> Result<(), JsValue> {
        if !self.database.ptr_eq(&Rc::downgrade(database)) {
            return Err(js_error(
                "rejected",
                "KV sync work belongs to another database handle",
            ));
        }
        exchange_history(database, transport, role, can_apply, &self.invalidations).await?;
        require_active(can_apply).map_err(|error| js_error("rejected", &error))?;
        self.completed.set(true);
        Ok(())
    }
}

#[wasm_bindgen]
impl KvSyncWork {
    /// Whether either side must compare the whole database.
    #[wasm_bindgen(getter)]
    pub fn all(&self) -> bool {
        self.invalidations.contains(&KvInvalidation::All)
    }

    /// Logical keys selected on this side.
    #[wasm_bindgen(getter)]
    pub fn keys(&self) -> Vec<String> {
        logical_keys(&self.invalidations)
    }
}

fn logical_keys(invalidations: &[KvInvalidation]) -> Vec<String> {
    invalidations
        .iter()
        .filter_map(|change| match change {
            KvInvalidation::Generation { key, .. } => Some(key),
            KvInvalidation::All => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .cloned()
        .collect()
}

/// Committed-change observation and acknowledgement for one peer.
#[wasm_bindgen]
pub struct KvChangeSubscription {
    database: Rc<Database>,
    checkpoint: ChangeSubscription,
    reader: ChangeSubscription,
    events: VecDeque<JsChangeEvent>,
}

impl KvChangeSubscription {
    pub(crate) fn new(database: Rc<Database>) -> Result<Self, JsValue> {
        let checkpoint = database
            .sync_changes()
            .map_err(|error| facade_error(error.into()))?;
        let mut reader = checkpoint.clone();
        let initial = reader.pending();
        reader.acknowledge(&initial);
        Ok(Self {
            database,
            checkpoint,
            reader,
            events: VecDeque::new(),
        })
    }

    fn read_events(&mut self) {
        if !self.events.is_empty() {
            return;
        }
        let work = self.reader.pending();
        let invalidations = self.database.committed_invalidations(&work);
        self.reader.acknowledge(&work);
        if invalidations.contains(&KvInvalidation::All) {
            self.events.push_back(JsChangeEvent { key: None });
        } else {
            self.events.extend(
                logical_keys(&invalidations)
                    .into_iter()
                    .map(|key| JsChangeEvent { key: Some(key) }),
            );
        }
    }

    async fn wait(&mut self) -> bool {
        loop {
            self.read_events();
            if !self.events.is_empty() {
                return true;
            }
            if !self.reader.changed().await {
                return false;
            }
        }
    }
}

#[wasm_bindgen]
impl KvChangeSubscription {
    /// Returns the next available reread hint.
    #[wasm_bindgen(js_name = nextEvent)]
    pub async fn next_event(&mut self) -> Option<JsChangeEvent> {
        self.read_events();
        self.events.pop_front()
    }

    /// Waits for a reread hint or a cancellation without polling.
    #[wasm_bindgen(js_name = waitForChanges)]
    pub async fn wait_for_changes(&mut self, cancel: js_sys::Promise) -> bool {
        let cancel = JsFuture::from(cancel);
        let wait = self.wait();
        futures_util::pin_mut!(wait, cancel);
        matches!(select(cancel, wait).await, Either::Right((true, _)))
    }

    /// Captures work after checking the durable IndexedDB revision.
    pub async fn pending(&mut self, all: bool) -> Result<KvSyncWork, JsValue> {
        self.database
            .refresh_commit_hints()
            .await
            .map_err(facade_error)?;
        let checkpoint = self.checkpoint.pending();
        let invalidations = if all {
            vec![KvInvalidation::All]
        } else {
            self.database.committed_invalidations(&checkpoint)
        };
        Ok(KvSyncWork {
            database: Rc::downgrade(&self.database),
            checkpoint,
            invalidations,
            completed: Cell::new(false),
        })
    }

    /// Advances this peer only after its captured work completed an exchange.
    pub fn acknowledge(&mut self, work: &KvSyncWork) -> bool {
        work.completed.get() && self.checkpoint.acknowledge(&work.checkpoint)
    }
}
