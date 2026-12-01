use core::time::Duration;

use futures_util::{FutureExt, StreamExt};
use ofdb_btree::ChangeEvent;
use ofdb_sync::ChangeSubscription;
use wasm_bindgen::prelude::*;

async fn next_change(subscription: &mut ChangeSubscription) -> Option<ChangeEvent> {
    let mut stream = subscription.events();
    let next = stream.next();
    futures_util::pin_mut!(next);
    loop {
        match next.as_mut().now_or_never() {
            Some(event) => return event,
            None => platform::sleep(Duration::ZERO).await,
        }
    }
}

/// A committed change event with its incremental Automerge blob.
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
    pub fn blob(&self) -> Vec<u8> {
        self.inner.blob.clone()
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
    pub async fn wait_for_changes(&mut self) -> bool {
        match next_change(&mut self.inner).await {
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
