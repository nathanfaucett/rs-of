use core::{future::ready, time::Duration};
use std::collections::VecDeque;

use futures_util::FutureExt;
use ofdb_kv::{Database, SyncConfig, SyncError, SyncRole, SyncTransport};
use ofdb_sync::{ChangeSubscription, StorageInvalidation};
use wasm_bindgen::prelude::*;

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
        .exchange_history(&mut channel, role, config, || {
            ready(require_active(can_apply))
        })
        .await
        .map_err(|error| {
            let kind = match &error {
                SyncError::PreApply(_) => "rejected",
                SyncError::Transport(error) => error.kind,
                SyncError::Codec(_) | SyncError::InvalidFrame | SyncError::UnexpectedMessage => {
                    "protocol"
                }
                SyncError::FrameTooLarge | SyncError::SessionTooLarge { .. } => "limit-exceeded",
                SyncError::UnsupportedVersion(_) => "unsupported",
                SyncError::Storage(_) => "storage",
            };
            crate::error::js_error(kind, &error.to_string())
        })
}

/// A wakeup identifying a key to reread after a local commit.
#[wasm_bindgen]
#[derive(Clone)]
pub struct JsChangeEvent {
    table: String,
    key: Vec<u8>,
    generation: u64,
}

#[wasm_bindgen]
impl JsChangeEvent {
    #[wasm_bindgen(getter)]
    pub fn table(&self) -> String {
        self.table.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn key(&self) -> Vec<u8> {
        self.key.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Committed-change observation for caller-owned synchronization.
#[wasm_bindgen]
pub struct KvChangeSubscription {
    inner: Option<ChangeSubscription>,
    queued: VecDeque<JsChangeEvent>,
}

impl KvChangeSubscription {
    pub(crate) fn new(mut inner: ChangeSubscription) -> Self {
        let initial = inner.pending();
        inner.acknowledge(&initial);
        Self {
            inner: Some(inner),
            queued: VecDeque::new(),
        }
    }

    fn drain_pending(&mut self) {
        let Some(inner) = self.inner.as_mut() else {
            return;
        };
        let work = inner.pending();
        if work.invalidations().is_empty() {
            return;
        }
        let generation = work.revision();
        for invalidation in work.invalidations() {
            let (table, key) = match invalidation {
                StorageInvalidation::All => (String::new(), Vec::new()),
                StorageInvalidation::Table(table) => (table.clone(), Vec::new()),
                StorageInvalidation::Key { table, key } => (table.clone(), key.clone()),
            };
            self.queued.push_back(JsChangeEvent {
                table,
                key,
                generation,
            });
        }
        inner.acknowledge(&work);
    }
}

#[wasm_bindgen]
impl KvChangeSubscription {
    /// Returns the next committed event currently available, or `null` when none is ready.
    #[wasm_bindgen(js_name = nextEvent)]
    pub async fn next_event(&mut self) -> Option<JsChangeEvent> {
        self.drain_pending();
        self.queued.pop_front()
    }

    /// Waits for a committed event and queues it for `nextEvent`.
    #[wasm_bindgen(js_name = waitForChanges)]
    pub async fn wait_for_changes(&mut self, active: js_sys::Function) -> bool {
        while check_active(&active) {
            self.drain_pending();
            if !self.queued.is_empty() {
                return true;
            }
            let Some(inner) = self.inner.as_mut() else {
                return false;
            };
            let changed = inner.changed();
            futures_util::pin_mut!(changed);
            while check_active(&active) {
                match changed.as_mut().now_or_never() {
                    Some(true) => break,
                    Some(false) => return false,
                    None => platform::sleep(Duration::ZERO).await,
                }
            }
        }
        false
    }

    /// Combines committed-change observation for several stores.
    pub fn merge(&mut self, mut other: KvChangeSubscription) {
        self.drain_pending();
        other.drain_pending();
        self.queued.extend(other.queued);
        self.inner = match (self.inner.take(), other.inner.take()) {
            (Some(left), Some(right)) => Some(left.merge(right)),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        };
    }
}
