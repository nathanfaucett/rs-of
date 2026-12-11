use js_sys::Function;
use of_chain_sdk::webrtc::FilesystemExchange;
use wasm_bindgen::prelude::*;

use super::{WebRtcChainAttempt, WebRtcChainPeer, endpoint, uuid};

#[wasm_bindgen]
impl WebRtcChainPeer {
    /// Uses this ChainTrust for a one-shot filesystem exchange, not SQL replication.
    pub async fn run_filesystem(
        &self,
        attempt: &mut WebRtcChainAttempt,
        peer: &[u8],
        store: &str,
        content: bool,
        answer: Option<String>,
        run: Function,
    ) -> Result<(), JsError> {
        let session = attempt
            .session
            .take()
            .ok_or_else(|| JsError::new("attempt already used"))?;
        let exchange = if content {
            FilesystemExchange::Content
        } else {
            FilesystemExchange::Metadata
        };
        session
            .synchronize_filesystem(
                &self.peer,
                endpoint(peer)?,
                uuid(store)?,
                exchange,
                answer,
                &run,
            )
            .await?;
        Ok(())
    }
}
