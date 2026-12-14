use std::collections::BTreeMap;

use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use ofdb_sql::history::{
    HistoryRevision, MAX_MESSAGE_BYTES, SessionConfig, SyncRole, SyncTransport,
};
use ofdb_sql::{Database, Uuid};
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
    send_fence: Option<(Database, u64)>,
    failure: Option<JsValue>,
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
        let result = if let Some((database, expected)) = &self.send_fence {
            let expected = *expected;
            let session: Session = JsValue::clone(self.session.as_ref()).unchecked_into();
            database
                .inspect_commit_revision(move |revision| {
                    if revision != expected {
                        return Err(JsError::new("Local history changed before publication").into());
                    }
                    session.send(data)
                })
                .await
                .map_err(|error| JsSqlHistoryTransportError::new(error.to_string()))?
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

fn session_ended(message: String) -> JsValue {
    crate::error::js_error("rejected", &message)
}

fn check(peer: &ReplicaPeer) -> Result<(), String> {
    if peer.active() {
        Ok(())
    } else {
        Err("SQL replica session ended".into())
    }
}

// One receipt tuple per peer scope. Opaque SQL metadata is not part of exported history.
type Publication = (String, String, String, HistoryRevision, HistoryRevision);
type Journal = BTreeMap<String, Publication>;

fn publication_value(
    (_, _, operation, expected, candidate): &Publication,
) -> Result<JsValue, JsValue> {
    let value = Object::new();
    Reflect::set(&value, &"operation".into(), &operation.as_str().into())?;
    Reflect::set(&value, &"expected".into(), &Uint8Array::from(&expected[..]))?;
    Reflect::set(
        &value,
        &"candidate".into(),
        &Uint8Array::from(&candidate[..]),
    )?;
    Ok(value.into())
}

async fn save_journal(
    database: &Database,
    peer: &ReplicaPeer,
    previous: Option<Vec<u8>>,
    journal: &Journal,
) -> Result<Vec<u8>, JsValue> {
    let bytes = serde_json::to_vec(journal).map_err(encoding_error)?;
    if !database
        .replace_initial_restore_tag_checked(previous, bytes.clone(), || check(peer))
        .await
        .map_err(crate::error::facade_error)?
    {
        return Err(JsError::new("Another SQL sync changed the publication journal").into());
    }
    Ok(bytes)
}

async fn exchange(
    database: &Database,
    peer: &ReplicaPeer,
    id: &str,
    intent: &str,
    publication: JsValue,
    send_fence: Option<(Database, u64)>,
) -> Result<JsValue, JsValue> {
    check(peer).map_err(session_ended)?;
    let session: Session = JsFuture::from(peer.open(id, intent, &publication)?)
        .await?
        .unchecked_into();
    let mut channel = Channel {
        session,
        send_fence,
        failure: None,
    };
    let session: Session = JsValue::clone(channel.session.as_ref()).unchecked_into();
    let result = database
        .exchange_resource_history_memory_checked(
            &mut channel,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || {
                check(peer)?;
                let failure = session.failure();
                if failure.is_undefined() {
                    Ok(())
                } else {
                    Err("SQL replica transport failed".into())
                }
            },
        )
        .await;
    if let Err(error) = result {
        let failure = channel.session.failure();
        return Err(channel
            .failure
            .take()
            .or_else(|| (!failure.is_undefined()).then_some(failure))
            .unwrap_or_else(|| {
                let error = crate::sql_history::JsSqlHistoryError::from(error);
                crate::error::js_error(&error.kind(), &error.message())
            }));
    }
    let receipt = JsFuture::from(channel.session.receipt()?).await?;
    check(peer).map_err(session_ended)?;
    let failure = channel.session.failure();
    if !failure.is_undefined() {
        return Err(failure);
    }
    Ok(receipt)
}

#[wasm_bindgen]
impl SqlDatabase {
    pub async fn pin_replica_history(&self) -> Result<SqlDatabase, JsValue> {
        Ok(SqlDatabase::from_database(
            self.database()
                .pin_history()
                .await
                .map_err(crate::error::facade_error)?
                .into_memory_database()
                .await
                .map_err(crate::error::facade_error)?,
        ))
    }
    pub async fn publish_replica_stage(
        &self,
        staged: &SqlDatabase,
        tuple: Option<String>,
        active: &Function,
    ) -> Result<(), JsValue> {
        self.database()
            .publish_replica_stage(
                staged.database(),
                tuple
                    .map(|json| serde_json::from_str(&json))
                    .transpose()
                    .map_err(encoding_error)?,
                || check_direct(active),
            )
            .await
            .map_err(crate::sql_history::history_error)
    }
    pub async fn resolve_replica_publication(
        &self,
        tuple: String,
        active: &Function,
    ) -> Result<bool, JsValue> {
        self.database()
            .resolve_replica_publication(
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
        let database = self.database();
        check(peer).map_err(session_ended)?;
        let mut previous = database
            .initial_restore_tag()
            .await
            .map_err(crate::error::facade_error)?;
        let mut journal: Journal = previous
            .as_deref()
            .map(serde_json::from_slice)
            .transpose()
            .map_err(encoding_error)?
            .unwrap_or_default();
        let pending = journal.get(&scope);
        if pending.is_none()
            && let Some(id) = established
        {
            exchange(database, peer, &id, "sync", JsValue::UNDEFINED, None).await?;
            return Ok(Some(id));
        }
        let pristine = database
            .initial_restore_is_eligible()
            .await
            .map_err(crate::error::facade_error)?;
        let id = JsFuture::from(peer.locate(!pristine && pending.is_none())?).await?;
        check(peer).map_err(session_ended)?;
        let Some(id) = id.as_string() else {
            if pending.is_some() {
                return Err(
                    JsError::new("The pending SQL publication destination is unavailable").into(),
                );
            }
            return Ok(None);
        };
        if let Some(record) = pending {
            if record.0 != id || record.1 != login {
                return Err(JsError::new(
                    "This session cannot resolve the pending SQL publication",
                )
                .into());
            }
            // Either outcome is terminal. Restage from current history rather than resending the candidate.
            JsFuture::from(peer.resolve(&id, &publication_value(record)?)?).await?;
            journal.remove(&scope);
            previous = Some(save_journal(database, peer, previous, &journal).await?);
        }

        let snapshot = Database::in_memory();
        let local = if pristine {
            snapshot.history_revision().await
        } else {
            database.history_revision().await
        }
        .map_err(crate::error::facade_error)?;
        let pinned = exchange(&snapshot, peer, &id, "pull", JsValue::UNDEFINED, None).await?;
        let remote = snapshot
            .history_revision()
            .await
            .map_err(crate::error::facade_error)?;
        if pinned
            .dyn_into::<Uint8Array>()
            .map_err(|_| JsError::new("Missing SQL snapshot revision"))?
            .to_vec()
            != remote
        {
            return Err(JsError::new("SQL snapshot did not match its pinned revision").into());
        }
        if snapshot
            .initial_restore_is_eligible()
            .await
            .map_err(crate::error::facade_error)?
        {
            if pristine {
                return Ok(None);
            }
            let upload = database
                .pin_history()
                .await
                .map_err(crate::error::facade_error)?
                .into_memory_database()
                .await
                .map_err(crate::error::facade_error)?;
            exchange(&upload, peer, &id, "upload", JsValue::UNDEFINED, None).await?;
            return Ok(Some(id));
        }
        validate_stage(validate, &snapshot).await?;
        if snapshot
            .history_revision()
            .await
            .map_err(crate::error::facade_error)?
            != remote
        {
            return Err(JsError::new("Validation changed the SQL snapshot").into());
        }
        if local == remote {
            return Ok(Some(id));
        }
        let candidate = if pristine {
            snapshot
        } else {
            let snapshot = SqlDatabase::from_database(snapshot);
            let staged = self.stage_history(&snapshot, policy).await?;
            let staged = staged.database().clone();
            let revision = staged
                .history_revision()
                .await
                .map_err(crate::error::facade_error)?;
            validate_stage(validate, &staged).await?;
            if staged
                .history_revision()
                .await
                .map_err(crate::error::facade_error)?
                != revision
            {
                return Err(JsError::new("Validation changed the staged SQL candidate").into());
            }
            staged
        };
        let revision = candidate
            .history_revision()
            .await
            .map_err(crate::error::facade_error)?;
        if revision != remote {
            let record = (
                id.clone(),
                login,
                Uuid::now_v7().to_string(),
                remote,
                revision,
            );
            let publication = publication_value(&record)?;
            journal.insert(scope.clone(), record);
            previous = Some(save_journal(database, peer, previous, &journal).await?);
            let commit = database
                .inspect_commit_revision(|revision| revision)
                .await
                .map_err(crate::error::facade_error)?;
            if database
                .history_revision()
                .await
                .map_err(crate::error::facade_error)?
                != local
            {
                return Err(JsError::new("Local history changed before publication").into());
            }
            exchange(
                &candidate,
                peer,
                &id,
                "publish",
                publication,
                Some((database.clone(), commit)),
            )
            .await?;
        }
        database
            .publish_local_history(&candidate, local, revision, None, || check(peer))
            .await
            .map_err(crate::sql_history::history_error)?;
        if journal.remove(&scope).is_some() {
            save_journal(database, peer, previous, &journal).await?;
        }
        Ok(Some(id))
    }
}

async fn validate_stage(validate: &Function, database: &Database) -> Result<(), JsValue> {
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
