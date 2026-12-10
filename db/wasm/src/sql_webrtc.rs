use of_chain_sdk::webrtc::BrowserWebRtc;
use of_chain_sdk::{ChainPeer, EndpointKey, EndpointPublicKey, Uuid};
use wasm_bindgen::prelude::*;

use crate::SqlDatabase;

#[wasm_bindgen]
pub struct WebRtcSqlPeer(ChainPeer);

#[wasm_bindgen]
pub struct WebRtcSqlAttempt {
    session: Option<BrowserWebRtc>,
    sdp: String,
}

fn uuid(value: &str) -> Result<Uuid, JsError> {
    Uuid::parse_str(value).map_err(JsError::from)
}

fn endpoint(bytes: &[u8]) -> Result<EndpointPublicKey, JsError> {
    bytes
        .try_into()
        .map_err(|_error| JsError::new("expected 32 bytes"))
}

#[wasm_bindgen]
impl WebRtcSqlPeer {
    /// A seed restores caller-owned identity; without one a new key is generated.
    #[wasm_bindgen(constructor)]
    pub fn new(chain: &str, protocol: &str, seed: Option<Vec<u8>>) -> Result<Self, JsError> {
        let key = match seed {
            Some(mut seed) => {
                let key = <&[u8; 32]>::try_from(seed.as_slice()).map(EndpointKey::from_seed);
                seed.fill(0);
                key.map_err(|_error| JsError::new("expected 32 seed bytes"))?
            }
            None => EndpointKey::generate()?,
        };
        Ok(Self(ChainPeer::new(uuid(chain)?, protocol, key)?))
    }

    pub fn public_key(&self) -> Vec<u8> {
        self.0.public_key().to_vec()
    }

    pub fn approve(&self, peer: &[u8]) -> Result<(), JsError> {
        Ok(self.0.approve(endpoint(peer)?)?)
    }

    pub fn revoke(&self, peer: &[u8]) -> Result<(), JsError> {
        self.0.revoke(endpoint(peer)?);
        Ok(())
    }

    pub fn register_sql(&mut self, store: &str, database: &SqlDatabase) -> Result<(), JsError> {
        Ok(self
            .0
            .register_sql(uuid(store)?, database.database().clone())?)
    }

    pub async fn synchronize(
        &self,
        peer: &[u8],
        store: &str,
        attempt: &mut WebRtcSqlAttempt,
        answer: Option<String>,
    ) -> Result<(), JsError> {
        let session = attempt
            .session
            .take()
            .ok_or_else(|| JsError::new("attempt already used"))?;
        Ok(session
            .synchronize(&self.0, endpoint(peer)?, uuid(store)?, answer)
            .await?)
    }
}

#[wasm_bindgen]
impl WebRtcSqlAttempt {
    /// Uses an RTCConfiguration, and an offer only when answering.
    pub async fn gather(ice: JsValue, offer: Option<String>) -> Result<Self, JsError> {
        let (session, sdp) = BrowserWebRtc::gather(&ice, offer).await?;
        Ok(Self {
            session: Some(session),
            sdp,
        })
    }

    #[wasm_bindgen(getter)]
    pub fn sdp(&self) -> String {
        self.sdp.clone()
    }
}
