use std::collections::btree_map::Entry;
use std::fmt::Display;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc as Shared;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc as Shared;

use ofdb_kv::{Database, SyncRole as KvRole};
use ofdb_sql::SyncRole;
use platform::timeout;
use tokio::sync::{Semaphore, watch};

use super::{ChainError, ChainPeer, ChainTransport, EndpointPublicKey, SESSION_TIMEOUT, Uuid};
use crate::admission::{authenticate, verifying_key};
use crate::kv::{attachment, check, exchange, parse_attachment};

pub struct Store {
    database: Shared<Database>,
    session: Semaphore,
}

impl ChainPeer {
    /// Registers a local KV database for an exact non-nil store ID.
    ///
    /// # Errors
    /// Rejects a nil or duplicate KV ID.
    pub fn register_kv(
        &mut self,
        id: Uuid,
        database: impl Into<Shared<Database>>,
    ) -> Result<(), ChainError> {
        if id.is_nil() {
            return Err(ChainError::InvalidRegistration);
        }
        let Entry::Vacant(slot) = self.kv_stores.entry(id) else {
            return Err(ChainError::InvalidRegistration);
        };
        slot.insert(Store {
            database: database.into(),
            session: Semaphore::new(1),
        });
        Ok(())
    }

    /// Reconciles the exact KV store over a fresh ordered channel. Both peers
    /// must register it. Revocation cancels later work, not committed batches.
    ///
    /// # Errors
    /// Rejects unapproved peers, missing stores, overlapping sessions and failed exchanges.
    pub async fn synchronize_kv<T: ChainTransport>(
        &self,
        peer: EndpointPublicKey,
        id: Uuid,
        mut wire: T,
    ) -> Result<(), ChainError>
    where
        T::Error: Display + platform::MaybeSend,
    {
        let mut approval = self.approval(peer)?;
        let store = self.kv_stores.get(&id).ok_or(ChainError::Denied)?;
        let _gate = store
            .session
            .try_acquire()
            .map_err(|_error| ChainError::Busy)?;
        let check = approval.clone();
        tokio::select! {
            biased;
            _ = approval.changed() => Err(ChainError::Denied),
            result = timeout(SESSION_TIMEOUT, self.exchange_kv(peer, id, store, &mut wire, &check)) => {
                result.unwrap_or(Err(ChainError::Denied))
            }
        }
    }

    async fn exchange_kv<T: ChainTransport>(
        &self,
        peer: EndpointPublicKey,
        id: Uuid,
        store: &Store,
        wire: &mut T,
        approval: &watch::Receiver<()>,
    ) -> Result<(), ChainError>
    where
        T::Error: Display + platform::MaybeSend,
    {
        let role = self.role(peer);
        authenticate(
            wire,
            role,
            self.chain,
            &self.protocol,
            &self.key,
            &verifying_key(peer)?,
        )
        .await?;
        check(approval)?;
        let expected = attachment(id);
        if role == SyncRole::Initiator {
            wire.send(expected.clone())
                .await
                .map_err(|_error| ChainError::Denied)?;
        }
        if parse_attachment(&wire.receive().await.map_err(|_error| ChainError::Denied)?)? != id {
            return Err(ChainError::Denied);
        }
        check(approval)?;
        let history_role = if role == SyncRole::Initiator {
            KvRole::Initiator
        } else {
            wire.send(expected)
                .await
                .map_err(|_error| ChainError::Denied)?;
            KvRole::Responder
        };
        exchange(&store.database, wire, history_role, approval).await?;
        wire.finish(role)
            .await
            .map_err(|_error| ChainError::ExchangeFailed)
    }
}
