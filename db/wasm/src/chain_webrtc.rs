use std::collections::BTreeSet;

use futures_util::lock::Mutex;
use js_sys::{Function, Promise, Uint8Array};
use of_chain_sdk::webrtc::{BrowserWebRtc, SignalKind};
use of_chain_sdk::{ChainPeer, EndpointKey, EndpointPublicKey, Uuid};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use zeroize::Zeroizing;

use crate::SqlDatabase;

mod kv;

#[wasm_bindgen]
pub struct WebRtcChainPeer {
    peer: ChainPeer,
    trust: Option<StoredTrust>,
}

#[wasm_bindgen(module = "/src/chain_webrtc_trust.js")]
extern "C" {
    type LocalTrust;
    #[wasm_bindgen(js_name = connectTrust)]
    fn connect_trust(
        name: &str,
        chain: &str,
        protocol: &str,
        mode: &str,
        approvals: Option<Uint8Array>,
        signal: &JsValue,
    ) -> Promise;
    #[wasm_bindgen(method)]
    fn seed(this: &LocalTrust) -> Promise;
    #[wasm_bindgen(method)]
    fn acl(this: &LocalTrust) -> Promise;
    #[wasm_bindgen(method, js_name = saveAcl)]
    fn save_acl(this: &LocalTrust, bytes: Uint8Array) -> Promise;
    #[wasm_bindgen(method)]
    fn close(this: &LocalTrust);
}

struct TrustLease(LocalTrust);

impl Drop for TrustLease {
    fn drop(&mut self) {
        self.0.close();
    }
}

struct StoredTrust {
    lease: TrustLease,
    approvals: Mutex<BTreeSet<EndpointPublicKey>>,
}

async fn trust_bytes(promise: Promise) -> Result<Uint8Array, JsError> {
    JsFuture::from(promise)
        .await
        .map_err(trust_error)?
        .dyn_into()
        .map_err(trust_error)
}

fn trust_error(error: JsValue) -> JsError {
    let message = js_sys::Reflect::get(&error, &"message".into())
        .ok()
        .and_then(|message| message.as_string());
    JsError::new(message.as_deref().unwrap_or("Chain trust storage failed"))
}

impl WebRtcChainPeer {
    async fn local(
        name: &str,
        chain: &str,
        protocol: &str,
        mode: &str,
        approvals: Option<Uint8Array>,
        signal: &JsValue,
    ) -> Result<Self, JsError> {
        let chain = uuid(chain)?;
        if name.is_empty() || name.len() > 128 {
            return Err(JsError::new("invalid local Chain trust name"));
        }
        // Validate the scope before creation can write to storage.
        if protocol.is_empty() || protocol.len() > 128 || chain.get_version_num() != 4 {
            return Err(JsError::new("invalid Chain trust scope"));
        }
        let lease = TrustLease(
            JsFuture::from(connect_trust(
                name,
                &chain.to_string(),
                protocol,
                mode,
                approvals,
                signal,
            ))
            .await
            .map_err(trust_error)?
            .unchecked_into(),
        );
        let bytes = trust_bytes(lease.0.seed()).await?;
        let seed = Zeroizing::new(bytes.to_vec());
        bytes.fill(0, 0, bytes.length());
        let key = EndpointKey::from_seed(
            seed.as_slice()
                .try_into()
                .map_err(|_error| JsError::new("invalid stored seed"))?,
        );
        let peer = ChainPeer::new(chain, protocol, key)?;
        let acl = trust_bytes(lease.0.acl()).await?.to_vec();
        let (keys, remainder) = acl.as_chunks::<32>();
        if !remainder.is_empty() || keys.len() > 256 {
            return Err(JsError::new("invalid stored ACL"));
        }
        let mut approvals = BTreeSet::new();
        for &key in keys {
            peer.approve(key)?;
            if !approvals.insert(key) {
                return Err(JsError::new("duplicate stored approval"));
            }
        }
        Ok(Self {
            peer,
            trust: Some(StoredTrust {
                lease,
                approvals: Mutex::new(approvals),
            }),
        })
    }

    async fn set_approval(&self, remote: EndpointPublicKey, approved: bool) -> Result<(), JsError> {
        self.peer.validate_peer_key(remote)?;
        if let Some(trust) = &self.trust {
            let mut approvals = trust.approvals.lock().await;
            let mut updated = approvals.clone();
            let changed = if approved {
                updated.insert(remote)
            } else {
                updated.remove(&remote)
            };
            if changed {
                if updated.len() > 256 {
                    return Err(JsError::new("Chain trust ACL limit exceeded"));
                }
                let bytes: Vec<u8> = updated.iter().flatten().copied().collect();
                JsFuture::from(trust.lease.0.save_acl(Uint8Array::from(bytes.as_slice())))
                    .await
                    .map_err(trust_error)?;
                *approvals = updated;
            }
            self.apply_approval(remote, approved)?;
        } else {
            self.apply_approval(remote, approved)?;
        }
        Ok(())
    }

    fn apply_approval(&self, remote: EndpointPublicKey, approved: bool) -> Result<(), JsError> {
        if approved {
            self.peer.approve(remote)?;
        } else {
            self.peer.revoke(remote);
        }
        Ok(())
    }
}

#[wasm_bindgen]
pub struct WebRtcChainAttempt {
    session: Option<BrowserWebRtc>,
    sdp: String,
    kind: SignalKind,
}

#[wasm_bindgen(module = "/src/chain_webrtc_signal.js")]
extern "C" {
    #[wasm_bindgen(js_name = exchangeSignal)]
    fn exchange_signal(challenge: bool, json: &str) -> Promise;
}

async fn signal(challenge: bool, message: Value) -> Result<String, JsError> {
    JsFuture::from(exchange_signal(challenge, &message.to_string()))
        .await
        .map_err(trust_error)?
        .as_string()
        .ok_or_else(|| JsError::new("invalid rendezvous response"))
}

fn public_hex(key: EndpointPublicKey) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(64);
    for byte in key {
        write!(&mut output, "{byte:02x}").expect("format Endpoint key");
    }
    output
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
impl WebRtcChainPeer {
    /// A seed restores caller-owned identity; without one a new key is generated.
    #[wasm_bindgen(constructor)]
    pub fn new(chain: &str, protocol: &str, seed: Option<Vec<u8>>) -> Result<Self, JsError> {
        let key = match seed {
            Some(seed) => {
                let seed = Zeroizing::new(seed);
                EndpointKey::from_seed(
                    seed.as_slice()
                        .try_into()
                        .map_err(|_error| JsError::new("expected 32 seed bytes"))?,
                )
            }
            None => EndpointKey::generate()?,
        };
        Ok(Self {
            peer: ChainPeer::new(uuid(chain)?, protocol, key)?,
            trust: None,
        })
    }

    /// Creates a new origin-local identity and empty ACL. Refuses an existing name.
    pub async fn create_local(name: &str, chain: &str, protocol: &str) -> Result<Self, JsError> {
        Self::local(name, chain, protocol, "create", None, &JsValue::UNDEFINED).await
    }

    /// Opens an existing record, without creating or recovering a missing key.
    pub async fn open_local(name: &str, chain: &str, protocol: &str) -> Result<Self, JsError> {
        Self::local(name, chain, protocol, "open", None, &JsValue::UNDEFINED).await
    }

    /// Opens committed trust or creates it only when the locked read finds no record.
    pub async fn open_or_create_local(
        name: &str,
        chain: &str,
        protocol: &str,
    ) -> Result<Self, JsError> {
        Self::local(
            name,
            chain,
            protocol,
            "open-or-create",
            None,
            &JsValue::UNDEFINED,
        )
        .await
    }

    /// Installs a previously authenticated public ACL with a fresh local identity.
    /// Never replaces an existing trust record or starts a session.
    pub async fn restore_local(
        name: &str,
        chain: &str,
        protocol: &str,
        previous_key: &[u8],
        approvals: Vec<u8>,
        signal: JsValue,
    ) -> Result<Self, JsError> {
        let previous = endpoint(previous_key)?;
        let (keys, remainder) = approvals.as_chunks::<32>();
        if !remainder.is_empty() || keys.len() > 256 {
            return Err(JsError::new("invalid backup ACL"));
        }
        let validation = ChainPeer::new(uuid(chain)?, protocol, EndpointKey::generate()?)?;
        validation.validate_peer_key(previous)?;
        let mut unique = BTreeSet::new();
        for &key in keys {
            validation.validate_peer_key(key)?;
            if key == previous || !unique.insert(key) {
                return Err(JsError::new("invalid backup approval"));
            }
        }
        Self::local(
            name,
            chain,
            protocol,
            "create",
            Some(Uint8Array::from(approvals.as_slice())),
            &signal,
        )
        .await
    }

    /// Returns only the public keys in the independently retained local ACL.
    pub async fn backup_approvals(&self) -> Result<Vec<u8>, JsError> {
        let trust = self
            .trust
            .as_ref()
            .ok_or_else(|| JsError::new("local trust required"))?;
        Ok(trust
            .approvals
            .lock()
            .await
            .iter()
            .flatten()
            .copied()
            .collect())
    }

    pub fn public_key(&self) -> Vec<u8> {
        self.peer.public_key().to_vec()
    }

    pub fn is_approved(&self, peer: &[u8]) -> Result<bool, JsError> {
        Ok(self.peer.is_approved(endpoint(peer)?))
    }

    pub async fn approve(&self, peer: &[u8]) -> Result<(), JsError> {
        self.set_approval(endpoint(peer)?, true).await
    }

    pub async fn revoke(&self, peer: &[u8]) -> Result<(), JsError> {
        self.set_approval(endpoint(peer)?, false).await
    }

    pub fn register_sql(&mut self, store: &str, database: &SqlDatabase) -> Result<(), JsError> {
        Ok(self
            .peer
            .register_sql(uuid(store)?, database.database().clone())?)
    }

    /// Registers staged exchange only. No raw SQL history route is installed for this ID.
    pub fn register_validated_sql(
        &mut self,
        store: &str,
        database: &SqlDatabase,
        policy: String,
        validate: Function,
    ) -> Result<(), JsError> {
        Ok(self.peer.register_validated_sql(
            uuid(store)?,
            database.database().clone(),
            move |a, b| {
                let policy = policy.clone();
                async move {
                    SqlDatabase::from_database(a)
                        .stage_history(&SqlDatabase::from_database(b), policy)
                        .await
                        .map(|stage| stage.database().clone())
                        .map_err(|_| "SQL merge rejected".into())
                }
            },
            move |stage| {
                let validate = validate.clone();
                async move {
                    crate::sql_replica::validate_stage(&validate, &stage)
                        .await
                        .map_err(|_| "SQL validation rejected".into())
                }
            },
        )?)
    }

    /// Publishes a local attempt to the same-origin rendezvous router.
    pub async fn publish_signal(
        &self,
        peer: &[u8],
        id: &str,
        attempt: &WebRtcChainAttempt,
    ) -> Result<(), JsError> {
        let remote = endpoint(peer)?;
        let id = uuid(id)?;
        if !self.peer.is_approved(remote) || attempt.session.is_none() {
            return Err(JsError::new("inactive Chain signaling attempt or approval"));
        }
        let key =
            json!({"chain": self.peer.chain(), "endpoint": public_hex(self.peer.public_key())});
        let challenge = signal(true, json!({"op": "challenge", "key": key})).await?;
        let nonce = serde_json::from_str(&challenge).map_err(JsError::from)?;
        let signature =
            self.peer
                .sign_webrtc_signal(remote, nonce, id, attempt.kind, &attempt.sdp)?;
        let empty = signal(false, json!({
            "op": "publish", "key": key, "recipient": public_hex(remote), "nonce": nonce,
            "attempt": id, "kind": attempt.kind, "sdp": attempt.sdp, "signature": signature.as_slice(),
        })).await?;
        if !empty.is_empty() {
            return Err(JsError::new("unexpected rendezvous publication response"));
        }
        Ok(())
    }

    /// Looks up an untrusted SDP hint for an approved Endpoint. The caller
    /// checks the attempt UUID before using an answer.
    pub async fn lookup_signal(&self, peer: &[u8]) -> Result<JsValue, JsError> {
        let remote = endpoint(peer)?;
        if !self.peer.is_approved(remote) {
            return Err(JsError::new("inactive Chain approval"));
        }
        let local = self.peer.public_key();
        let (offerer, answerer) = if local < remote {
            (local, remote)
        } else {
            (remote, local)
        };
        let hint = signal(
            false,
            json!({"op": "lookup", "chain": self.peer.chain(),
            "offerer": public_hex(offerer), "answerer": public_hex(answerer) }),
        )
        .await?;
        js_sys::JSON::parse(&hint).map_err(trust_error)
    }

    pub async fn synchronize(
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
            .synchronize(&self.peer, endpoint(peer)?, uuid(store)?, answer)
            .await?)
    }
}

#[wasm_bindgen]
impl WebRtcChainAttempt {
    /// Uses an RTCConfiguration, and an offer only when answering.
    pub async fn gather(ice: JsValue, offer: Option<String>) -> Result<Self, JsError> {
        let kind = if offer.is_some() {
            SignalKind::Answer
        } else {
            SignalKind::Offer
        };
        let (session, sdp) = BrowserWebRtc::gather(&ice, offer).await?;
        Ok(Self {
            session: Some(session),
            sdp,
            kind,
        })
    }

    #[wasm_bindgen(getter)]
    pub fn sdp(&self) -> String {
        self.sdp.clone()
    }
}

mod filesystem;
