use core::{future::ready, time::Duration};

use futures_util::{FutureExt, StreamExt};
use ofdb_kv::{Database, SyncConfig, SyncError, SyncRole, SyncTransport, history::Rejection};
use ofdb_sync::{ChangeEvent, ChangeSubscription};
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
                SyncError::Transport(error) | SyncError::BatchRejected(error) => error.kind,
                SyncError::Codec(_) | SyncError::InvalidFrame | SyncError::UnexpectedMessage => {
                    "protocol"
                }
                SyncError::FrameTooLarge
                | SyncError::Capacity { .. }
                | SyncError::SessionTooLarge { .. }
                | SyncError::Rejected(Rejection::Capacity) => "limit-exceeded",
                SyncError::Validation(_) | SyncError::Rejected(Rejection::Validation) => "validation",
                SyncError::Rejected(Rejection::Access) => "rejected",
                SyncError::Interrupted | SyncError::Rejected(Rejection::Interrupted) => "transport",
                SyncError::Rejected(Rejection::Protocol) => "protocol",
                SyncError::Rejected(Rejection::Storage) => "storage",
                SyncError::Storage(_) => "storage",
            };
            crate::error::js_error(kind, &error.to_string())
        })
}

async fn next_change(
    subscription: &mut ChangeSubscription,
    active: &js_sys::Function,
) -> Option<ChangeEvent> {
    let mut stream = subscription.events();
    let next = stream.next();
    futures_util::pin_mut!(next);
    while check_active(active) {
        match next.as_mut().now_or_never() {
            Some(event) => return event,
            None => platform::sleep(Duration::ZERO).await,
        }
    }
    None
}

/// A wakeup identifying a key to reread after a local commit.
#[wasm_bindgen]
#[derive(Clone)]
pub struct JsChangeEvent {
    inner: ChangeEvent,
}

#[wasm_bindgen]
impl JsChangeEvent {
    #[wasm_bindgen(getter)]
    pub fn table(&self) -> String {
        self.inner.key.table.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn key(&self) -> Vec<u8> {
        self.inner.key.key.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn generation(&self) -> u64 {
        self.inner.generation
    }
}

impl From<ChangeEvent> for JsChangeEvent {
    fn from(inner: ChangeEvent) -> Self {
        Self { inner }
    }
}

/// Committed-change observation for caller-owned synchronization.
#[wasm_bindgen]
pub struct KvChangeSubscription {
    inner: ChangeSubscription,
    cached_event: std::sync::Mutex<Option<JsChangeEvent>>,
}

impl KvChangeSubscription {
    pub(crate) fn new(inner: ChangeSubscription) -> Self {
        Self {
            inner,
            cached_event: std::sync::Mutex::new(None),
        }
    }
}

#[wasm_bindgen]
impl KvChangeSubscription {
    /// Returns the next committed event currently available, or `null` when none is ready.
    #[wasm_bindgen(js_name = nextEvent)]
    pub async fn next_event(&mut self) -> Option<JsChangeEvent> {
        if let Ok(mut cached) = self.cached_event.lock()
            && let Some(event) = cached.take()
        {
            return Some(event);
        }
        let mut stream = self.inner.events();
        let next = stream.next();
        futures_util::pin_mut!(next);
        next.as_mut()
            .now_or_never()
            .flatten()
            .map(JsChangeEvent::from)
    }

    /// Waits for a committed event and caches it for `next_event`.
    #[wasm_bindgen(js_name = waitForChanges)]
    pub async fn wait_for_changes(&mut self, active: js_sys::Function) -> bool {
        if !check_active(&active) {
            return false;
        }
        if self
            .cached_event
            .lock()
            .is_ok_and(|cached| cached.is_some())
        {
            return true;
        }
        match next_change(&mut self.inner, &active).await {
            Some(event) => {
                if let Ok(mut cached) = self.cached_event.lock() {
                    *cached = Some(JsChangeEvent::from(event));
                }
                true
            }
            None => false,
        }
    }

    /// Combines committed-change observation for several stores.
    pub fn merge(&mut self, other: KvChangeSubscription) {
        let other_inner = other.inner;
        let self_inner = std::mem::replace(&mut self.inner, other_inner.clone());
        self.inner = self_inner.merge(other_inner);
    }
}
