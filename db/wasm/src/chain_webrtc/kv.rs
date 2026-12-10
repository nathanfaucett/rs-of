use wasm_bindgen::prelude::*;

use super::{WebRtcChainAttempt, WebRtcChainPeer, endpoint, uuid};
use crate::KvDatabase;

#[wasm_bindgen]
impl WebRtcChainPeer {
    /// Registers the open KV database for this exact Chain and store ID.
    pub fn register_kv(&mut self, store: &str, database: &KvDatabase) -> Result<(), JsError> {
        Ok(self.peer.register_kv(uuid(store)?, database.database())?)
    }

    /// Admits the approved peer and exchanges KV history over one fresh attempt.
    pub async fn synchronize_kv(
        &self,
        peer: &[u8],
        store: &str,
        attempt: &mut WebRtcChainAttempt,
        answer: Option<String>,
    ) -> Result<(), JsError> {
        let session = attempt
            .session
            .take()
            .ok_or_else(|| JsError::new("attempt already used"))?;
        Ok(session
            .synchronize_kv(&self.peer, endpoint(peer)?, uuid(store)?, answer)
            .await?)
    }
}
