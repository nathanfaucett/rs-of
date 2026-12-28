use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use ofdb_sql::history::{HistoryRevision, MAX_MESSAGE_BYTES, SyncError, SyncTransport};
use ofdb_sql::{
    HistoryReplicaChannel, HistoryReplicaPeer, PublicationFence, ReplicaError, ReplicaIntent,
};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::sql::SqlDatabase;
use crate::sync::JsSqlHistoryTransportError;

#[wasm_bindgen(typescript_custom_section)]
const PEER_TYPES: &str = r#"
export type SqlPublication = { operation: string; expected: Uint8Array; candidate: Uint8Array };
export type SqlReplicaIntent = "sync" | "pull" | "upload" | "publish";
export interface SqlReplicaSession {
  send(frame: Uint8Array): void;
  receive(): Promise<Uint8Array>;
  close(): void;
  failure(): unknown;
  receipt(): Promise<Uint8Array | void>;
}
export interface SqlReplicaPeer {
  active(): boolean;
  locate(create: boolean): Promise<string | undefined>;
  open(id: string, intent: SqlReplicaIntent, publication: SqlPublication | undefined): Promise<SqlReplicaSession>;
  resolve(id: string, publication: SqlPublication): Promise<boolean>;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "SqlReplicaPeer")]
    pub type ReplicaPeer;

    #[wasm_bindgen(method, structural)]
    fn active(this: &ReplicaPeer) -> bool;
    #[wasm_bindgen(method, structural, catch)]
    fn locate(this: &ReplicaPeer, create: bool) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn open(
        this: &ReplicaPeer,
        id: &str,
        intent: &str,
        publication: &JsValue,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn resolve(this: &ReplicaPeer, id: &str, publication: &JsValue) -> Result<Promise, JsValue>;

    type Session;
    #[wasm_bindgen(method, structural, catch)]
    fn send(this: &Session, frame: Uint8Array) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn receive(this: &Session) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, structural)]
    fn failure(this: &Session) -> JsValue;
    #[wasm_bindgen(method, structural, catch)]
    fn receipt(this: &Session) -> Result<Promise, JsValue>;
    #[wasm_bindgen(method, structural)]
    fn close(this: &Session);
}

struct Channel {
    session: Session,
    send_fence: Option<PublicationFence>,
    failure: Option<JsValue>,
    pull: bool,
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.session.close();
    }
}

impl Channel {
    fn transport_error(&mut self, cause: JsValue) -> JsSqlHistoryTransportError {
        self.failure = Some(cause);
        JsSqlHistoryTransportError::new("SQL replica transport failed".into())
    }
}

impl SyncTransport for Channel {
    type Error = JsSqlHistoryTransportError;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
        let data = Uint8Array::from(frame.as_slice());
        let result = if let Some(fence) = &self.send_fence {
            let session: Session = JsValue::clone(self.session.as_ref()).unchecked_into();
            fence
                .send(move || session.send(data))
                .await
                .map_err(|error| JsSqlHistoryTransportError::new(error.to_string()))?
                .unwrap_or_else(|| {
                    Err(JsError::new("Local history changed before publication").into())
                })
        } else {
            self.session.send(data)
        };
        let sent = result.map_err(|cause| self.transport_error(cause))?;
        if sent.is_instance_of::<Promise>() {
            JsFuture::from(Promise::from(sent))
                .await
                .map_err(|cause| self.transport_error(cause))?;
        }
        Ok(())
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        let promise = self
            .session
            .receive()
            .map_err(|cause| self.transport_error(cause))?;
        let value = JsFuture::from(promise)
            .await
            .map_err(|cause| self.transport_error(cause))?;
        let bytes: Uint8Array = value.dyn_into().map_err(|_| {
            JsSqlHistoryTransportError::classified(
                "protocol",
                "Expected a SQL history frame".into(),
            )
        })?;
        if bytes.length() as usize > MAX_MESSAGE_BYTES {
            return Err(JsSqlHistoryTransportError::classified(
                "limit-exceeded",
                "SQL history frame exceeds its limit".into(),
            ));
        }
        Ok(bytes.to_vec())
    }
}

fn encoding_error(error: serde_json::Error) -> JsValue {
    crate::error::js_error("internal", &error.to_string())
}

fn publication_value(
    operation: &str,
    expected: HistoryRevision,
    candidate: HistoryRevision,
) -> Result<JsValue, JsValue> {
    let value = Object::new();
    Reflect::set(&value, &"operation".into(), &operation.into())?;
    Reflect::set(&value, &"expected".into(), &Uint8Array::from(&expected[..]))?;
    Reflect::set(
        &value,
        &"candidate".into(),
        &Uint8Array::from(&candidate[..]),
    )?;
    Ok(value.into())
}

struct PeerAdapter<'a>(&'a ReplicaPeer);

impl HistoryReplicaPeer for PeerAdapter<'_> {
    type Error = JsValue;
    type Channel = Channel;

    fn active(&self) -> bool {
        self.0.active()
    }

    async fn locate(&self, create: bool) -> Result<Option<String>, JsValue> {
        Ok(JsFuture::from(self.0.locate(create)?).await?.as_string())
    }

    async fn open(&self, id: &str, intent: ReplicaIntent) -> Result<Channel, JsValue> {
        let (intent, publication, fence) = match intent {
            ReplicaIntent::Sync => ("sync", JsValue::UNDEFINED, None),
            ReplicaIntent::Pull => ("pull", JsValue::UNDEFINED, None),
            ReplicaIntent::Upload => ("upload", JsValue::UNDEFINED, None),
            ReplicaIntent::Publish {
                operation,
                expected,
                candidate,
                fence,
            } => (
                "publish",
                publication_value(&operation, expected, candidate)?,
                Some(fence),
            ),
        };
        let session = JsFuture::from(self.0.open(id, intent, &publication)?)
            .await?
            .unchecked_into();
        Ok(Channel {
            session,
            send_fence: fence,
            failure: None,
            pull: intent == "pull",
        })
    }

    async fn resolve(
        &self,
        id: &str,
        operation: &str,
        expected: HistoryRevision,
        candidate: HistoryRevision,
    ) -> Result<(), JsValue> {
        JsFuture::from(
            self.0
                .resolve(id, &publication_value(operation, expected, candidate)?)?,
        )
        .await?;
        Ok(())
    }
}

impl HistoryReplicaChannel for Channel {
    type PeerError = JsValue;

    fn failure_probe(&self) -> impl Fn() -> Option<JsValue> + use<> {
        let session: Session = JsValue::clone(self.session.as_ref()).unchecked_into();
        move || {
            let cause = session.failure();
            (!cause.is_undefined()).then_some(cause)
        }
    }

    fn exchange_error(
        &mut self,
        error: ofdb_sql::history::SyncError<JsSqlHistoryTransportError>,
    ) -> JsValue {
        self.failure
            .take()
            .or_else(|| self.failure_probe()())
            .unwrap_or_else(|| exchange_error(error))
    }

    async fn receipt(&self) -> Result<Option<HistoryRevision>, JsValue> {
        let receipt = JsFuture::from(self.session.receipt()?).await?;
        if !self.pull {
            return Ok(None);
        }
        Ok(receipt
            .dyn_into::<Uint8Array>()
            .ok()
            .and_then(|bytes| bytes.to_vec().try_into().ok()))
    }
}

#[wasm_bindgen]
impl SqlDatabase {
    pub async fn serve_replica_snapshot(
        &self,
        transport: &mut crate::sync::JsSqlSyncTransport,
        active: &Function,
    ) -> Result<Vec<u8>, JsValue> {
        self.database()
            .history_session()
            .serve_replica_snapshot(transport, || check_direct(active), exchange_error)
            .await
            .map(|revision| revision.to_vec())
            .map_err(replica_error)
    }

    pub async fn receive_replica(
        &self,
        transport: &mut crate::sync::JsSqlSyncTransport,
        tuple: Option<String>,
        active: &Function,
        validate: &Function,
    ) -> Result<(), JsValue> {
        self.database()
            .history_session()
            .receive_replica(
                transport,
                tuple
                    .map(|json| serde_json::from_str(&json))
                    .transpose()
                    .map_err(encoding_error)?,
                || check_direct(active),
                |stage| async move { validate_stage(validate, &stage).await },
                exchange_error,
            )
            .await
            .map_err(replica_error)
    }

    pub async fn resolve_replica_publication(
        &self,
        tuple: String,
        active: &Function,
    ) -> Result<bool, JsValue> {
        self.database()
            .history_session()
            .resolve_local_publication(
                serde_json::from_str(&tuple).map_err(encoding_error)?,
                || check_direct(active),
            )
            .await
            .map_err(crate::sql_history::history_error)
    }
    /// Reconcile one authorized replica; the caller schedules wakeups and supplies transport.
    pub async fn sync_replica(
        &self,
        peer: &ReplicaPeer,
        scope: String,
        login: String,
        established: Option<String>,
        policy: String,
        validate: &Function,
    ) -> Result<Option<String>, JsValue> {
        let policy = crate::sql::HistoryPolicy::parse(&policy)?;
        let columns = policy.columns();
        self.database()
            .history_session()
            .reconcile_replica(
                &PeerAdapter(peer),
                scope,
                login,
                established,
                &policy.records(&columns),
                |stage| async move { validate_stage(validate, &stage).await },
            )
            .await
            .map_err(replica_error)
    }
}

fn replica_error(error: ReplicaError<JsValue>) -> JsValue {
    match error {
        ReplicaError::Storage(error) => crate::error::facade_error(error),
        ReplicaError::Publication(SyncError::DestinationChanged) => {
            crate::error::js_error("conflict", "destination history revision changed")
        }
        ReplicaError::Publication(error) => crate::sql_history::history_error(error),
        ReplicaError::Journal(error) => encoding_error(error),
        ReplicaError::Protocol(message) => JsError::new(message).into(),
        ReplicaError::Ended(message) => crate::error::js_error("rejected", &message),
        ReplicaError::Peer(error) => error,
    }
}

fn exchange_error(error: ofdb_sql::history::SyncError<JsSqlHistoryTransportError>) -> JsValue {
    let error = crate::sql_history::JsSqlHistoryError::from(error);
    crate::error::js_error(&error.kind(), &error.message())
}

async fn validate_stage(validate: &Function, database: &ofdb_sql::Database) -> Result<(), JsValue> {
    let stage: JsValue = SqlDatabase::from_database(database.clone()).into();
    JsFuture::from(Promise::resolve(
        &validate.call1(&JsValue::UNDEFINED, &stage)?,
    ))
    .await?;
    Ok(())
}

fn check_direct(active: &Function) -> Result<(), String> {
    crate::sync::check_active(active)
        .then_some(())
        .ok_or_else(|| "SQL replica session ended".into())
}
