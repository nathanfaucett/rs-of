use std::rc::Rc;

use js_sys::{Function, Promise};
use tokio::sync::{Mutex, watch};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise};

use crate::{ChainError, ChainPeer, ChainTransport, EndpointPublicKey, SyncTransport, Uuid};

use super::{super::FilesystemExchange, BrowserWebRtc};

impl BrowserWebRtc {
    /// Calls `run(send, receive)` only after mutual admission and exact store attachment.
    /// The frame functions expire when the exchange completes, is revoked, or times out.
    ///
    /// # Errors
    /// Rejects failed admission, the wrong resource, and failed callback or transport work.
    pub async fn synchronize_filesystem(
        self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
        store: Uuid,
        exchange: FilesystemExchange,
        answer: Option<String>,
        run: &Function,
    ) -> Result<(), ChainError> {
        let wire = self.connect(peer, remote, answer).await?;
        peer.with_browser_filesystem(remote, wire, exchange.claim(store), |wire, role| async move {
            let wire = Rc::new(Mutex::new(wire));
            let (scope, cancellation) = watch::channel(());
            let receiving = cancellation.clone();
            // Weak references keep a pending JS promise from retaining the channel after revocation.
            let tx = Rc::downgrade(&wire);
            let rx = tx.clone();
            let send = Closure::<dyn Fn(String) -> Promise>::new(move |frame: String| {
                let result = tx.upgrade();
                let mut cancel = cancellation.clone();
                future_to_promise(async move {
                    let wire = result.ok_or_else(closed)?;
                    tokio::select! {
                        biased;
                        _ = cancel.changed() => return Err(closed()),
                        result = async { wire.lock().await.send(frame.into_bytes()).await } => result.map_err(js_error)?,
                    }
                    Ok(JsValue::UNDEFINED)
                })
            });
            let receive = Closure::<dyn Fn() -> Promise>::new(move || {
                let result = rx.upgrade();
                let mut cancel = receiving.clone();
                future_to_promise(async move {
                    let wire = result.ok_or_else(closed)?;
                    let frame = tokio::select! {
                        biased;
                        _ = cancel.changed() => return Err(closed()),
                        result = async { wire.lock().await.receive().await } => result.map_err(js_error)?,
                    };
                    let frame = String::from_utf8(frame).map_err(js_error)?;
                    Ok(JsValue::from_str(&frame))
                })
            });
            let result = run.call2(&JsValue::NULL, send.as_ref(), receive.as_ref())
                .map_err(|_| ChainError::ExchangeFailed)?;
            JsFuture::from(Promise::resolve(&result)).await.map_err(|_| ChainError::ExchangeFailed)?;
            drop(scope);
            wire.lock().await.finish(role).await.map_err(|_| ChainError::ExchangeFailed)
        }).await
    }
}

fn closed() -> JsValue {
    JsError::new("filesystem channel closed").into()
}
fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsError::new(&error.to_string()).into()
}
