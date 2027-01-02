#![allow(
    clippy::future_not_send,
    reason = "browser JS promises stay on the calling thread"
)]

use core::time::Duration;

use js_sys::{Promise, Uint8Array};
use wasm_bindgen::prelude::*;

use crate::{Error, OperationControl, OrderedFrames, SyncError};

#[wasm_bindgen(typescript_custom_section)]
const FRAME_TRANSPORT: &str = r#"
export interface FileSystemFrameTransport {
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  canApply(): boolean;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "FileSystemFrameTransport")]
    #[derive(Clone)]
    pub type FrameTransport;

    #[wasm_bindgen(method, catch, js_name = send)]
    fn send_frame(this: &FrameTransport, frame: Uint8Array) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, catch, js_name = receive)]
    fn receive_frame(this: &FrameTransport) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, catch, js_name = canApply)]
    fn can_apply(this: &FrameTransport) -> Result<bool, JsValue>;
}

impl FrameTransport {
    pub fn control(&self) -> OperationControl<String> {
        let frames = self.clone();
        OperationControl::new(move |_, _| {
            let active = frames.check().is_ok();
            Box::pin(async move { active })
        })
    }
}

pub async fn run_with_deadline<T>(
    control: &OperationControl<String>,
    exchange: impl Future<Output = Result<T, SyncError>>,
) -> Result<T, SyncError> {
    let mut exchange = core::pin::pin!(exchange);
    tokio::select! {
        biased;
        () = ofdb_platform::sleep(Duration::from_secs(120)) => {
            control.cancel();
            let _ = exchange.await;
            Err(Error::Cancelled.into())
        }
        result = &mut exchange => result,
    }
}

impl OrderedFrames for FrameTransport {
    fn check(&self) -> Result<(), Error> {
        if self.can_apply() == Ok(true) {
            Ok(())
        } else {
            Err(Error::PermissionDenied)
        }
    }

    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.send_frame(Uint8Array::from(frame.as_slice()))
            .map_err(|_error| Error::Offline)?
            .await
            .map_err(|_error| Error::Offline)?;
        Ok(())
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        let value = self
            .receive_frame()
            .map_err(|_error| Error::Offline)?
            .await
            .map_err(|_error| Error::Offline)?;
        let frame = value
            .dyn_into::<Uint8Array>()
            .map_err(|_error| Error::InvalidSyncFrame("invalid file session frame".into()))?;
        if frame.length() as usize > max_bytes {
            return Err(Error::SyncFrameTooLarge);
        }
        Ok(frame.to_vec())
    }
}
