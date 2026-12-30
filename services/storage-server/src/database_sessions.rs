#![allow(
    clippy::redundant_pub_crate,
    reason = "public structs for database sessions"
)]
#![allow(clippy::clone_on_ref_ptr, reason = "test code clones for convenience")]
use std::{
    any::Any,
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex, Weak},
};

use iroh::EndpointId;
use ofdb_kv::history::{self, Continuation, SyncRole};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, watch};
use tokio_util::sync::CancellationToken;

use crate::database_protocol::{DatabaseKind, DatabaseResourceDescriptor};

pub(crate) type Key = (EndpointId, String, String, String, DatabaseKind);

#[derive(Default)]
pub(crate) struct DatabaseSessions {
    sessions: Mutex<BTreeMap<Key, Weak<Session>>>,
    checkpoints: Mutex<BTreeMap<Key, Retained>>,
}

/// What one peer still needs from one opened Replica, under one admission generation.
struct Retained {
    generation: u64,
    replica: Weak<dyn Any + Send + Sync>,
    checkpoint: Arc<dyn Any + Send + Sync>,
}

pub(crate) struct KvCheckpoint {
    progress: AsyncMutex<KvProgress>,
}

struct KvProgress {
    changes: ofdb_sync::ChangeSubscription,
    continuation: Continuation,
    retry_full: bool,
}

impl KvCheckpoint {
    /// Exchanges the work pending at this checkpoint. A failure makes the next
    /// exchange broad, which resumes at the last verified range.
    pub(crate) async fn exchange<T, Q, U>(
        &self,
        database: &ofdb_kv::Database,
        transport: &mut T,
        role: SyncRole,
        config: ofdb_kv::SyncConfig,
        check: Q,
    ) -> Result<(), history::Error<io::Error>>
    where
        T: ofdb_sql::SyncTransport<Error = io::Error> + Send,
        Q: Fn() -> U + Send,
        U: Future<Output = Result<(), String>> + Send,
    {
        let mut progress = self.progress.lock().await;
        let work = progress.changes.pending();
        let invalidations = if progress.retry_full {
            vec![ofdb_kv::KvInvalidation::All]
        } else {
            database.committed_invalidations(&work)
        };
        progress.retry_full = true;
        database
            .exchange_history_selected(
                &mut Resumable {
                    transport,
                    continuation: &mut progress.continuation,
                },
                role,
                config,
                &invalidations,
                check,
            )
            .await?;
        progress.changes.acknowledge(&work);
        progress.retry_full = false;
        drop(progress);
        Ok(())
    }
}

struct Resumable<'a, T> {
    transport: &'a mut T,
    continuation: &'a mut Continuation,
}

impl<T: ofdb_sql::SyncTransport<Error = io::Error> + Send> history::SyncTransport
    for Resumable<'_, T>
{
    type Error = io::Error;

    fn continuation(&mut self) -> Option<&mut Continuation> {
        Some(self.continuation)
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.transport.receive().await
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.transport.send(frame).await
    }
}

struct Session {
    serial: Arc<AsyncMutex<()>>,
    outbound: watch::Sender<Option<CancellationToken>>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            serial: Arc::default(),
            outbound: watch::channel(None).0,
        }
    }
}

pub(crate) struct SessionPermit {
    session: Arc<Session>,
    _guard: OwnedMutexGuard<()>,
    pub(crate) cancellation: CancellationToken,
    outbound: bool,
}

impl DatabaseSessions {
    pub(crate) fn key(peer: EndpointId, resource: &DatabaseResourceDescriptor) -> Key {
        (
            peer,
            resource.owner_subject.clone(),
            resource.application_id.clone(),
            resource.database_id.clone(),
            resource.kind,
        )
    }

    /// Returns the retained checkpoint of this key, or a new one if the admission
    /// generation or the opened Replica changed.
    pub(crate) fn checkpoint<R, C>(
        &self,
        key: &Key,
        generation: u64,
        replica: &Arc<R>,
        create: impl FnOnce() -> io::Result<C>,
    ) -> io::Result<Arc<C>>
    where
        R: Any + Send + Sync,
        C: Any + Send + Sync,
    {
        const MAX_CHECKPOINTS: usize = 256;
        let mut checkpoints = self
            .checkpoints
            .lock()
            .expect("sync checkpoints are unpoisoned");
        let replica: Weak<dyn Any + Send + Sync> = Arc::<R>::downgrade(replica);
        if let Some(retained) = checkpoints.get(key)
            && retained.generation == generation
            && retained.replica.ptr_eq(&replica)
            && let Ok(checkpoint) = Arc::clone(&retained.checkpoint).downcast()
        {
            return Ok(checkpoint);
        }
        checkpoints.remove(key);
        checkpoints.retain(|_, retained| {
            retained.generation == generation && retained.replica.strong_count() > 0
        });
        if checkpoints.len() >= MAX_CHECKPOINTS {
            checkpoints.pop_first();
        }
        let checkpoint = Arc::new(create()?);
        checkpoints.insert(
            key.clone(),
            Retained {
                generation,
                replica,
                checkpoint: Arc::<C>::clone(&checkpoint),
            },
        );
        drop(checkpoints);
        Ok(checkpoint)
    }

    pub(crate) fn kv_checkpoint(
        &self,
        key: &Key,
        generation: u64,
        database: &Arc<ofdb_kv::Database>,
    ) -> io::Result<Arc<KvCheckpoint>> {
        self.checkpoint(key, generation, database, || {
            Ok(KvCheckpoint {
                progress: AsyncMutex::new(KvProgress {
                    changes: database.sync_changes()?,
                    continuation: Continuation::default(),
                    retry_full: false,
                }),
            })
        })
    }

    pub(crate) fn discard_checkpoint(&self, key: &Key) {
        self.checkpoints
            .lock()
            .expect("sync checkpoints are unpoisoned")
            .remove(key);
    }

    fn session(&self, peer: EndpointId, resource: &DatabaseResourceDescriptor) -> Arc<Session> {
        let mut sessions = self
            .sessions
            .lock()
            .expect("database session map is unpoisoned");
        sessions.retain(|_, session| session.strong_count() > 0);
        let key = Self::key(peer, resource);
        if let Some(session) = sessions.get(&key).and_then(Weak::upgrade) {
            return session;
        }
        let session = Arc::new(Session::default());
        sessions.insert(key, Arc::downgrade(&session));
        session
    }

    pub(crate) async fn outbound(
        &self,
        peer: EndpointId,
        resource: &DatabaseResourceDescriptor,
    ) -> SessionPermit {
        let session = self.session(peer, resource);
        let guard = session.serial.clone().lock_owned().await;
        let cancellation = CancellationToken::new();
        session.outbound.send_replace(Some(cancellation.clone()));
        SessionPermit {
            session,
            _guard: guard,
            cancellation,
            outbound: true,
        }
    }

    pub(crate) async fn inbound(
        &self,
        local: EndpointId,
        peer: EndpointId,
        resource: &DatabaseResourceDescriptor,
    ) -> SessionPermit {
        let session = self.session(peer, resource);
        let prefer_inbound = local.to_string() > peer.to_string();
        let mut outbound = session.outbound.subscribe();
        let acquire = session.serial.clone().lock_owned();
        tokio::pin!(acquire);
        let guard = loop {
            // Publication can follow serial-lock acquisition on another thread.
            // Keep observing it while waiting so the preferred inbound breaks inversion.
            if prefer_inbound && let Some(cancellation) = outbound.borrow_and_update().as_ref() {
                cancellation.cancel();
            }
            tokio::select! {
                biased;
                _ = outbound.changed(), if prefer_inbound => {}
                guard = &mut acquire => break guard,
            }
        };
        SessionPermit {
            session,
            _guard: guard,
            cancellation: CancellationToken::new(),
            outbound: false,
        }
    }
}

impl Drop for SessionPermit {
    fn drop(&mut self) {
        if self.outbound {
            self.session.outbound.send_replace(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{future::poll_fn, task::Poll};

    use tokio_util::sync::CancellationToken;

    use super::{DatabaseSessions, SessionPermit};
    use crate::database_protocol::{DatabaseKind, DatabaseResourceDescriptor};

    #[tokio::test]
    async fn inbound_observes_outbound_token_published_after_it_started_waiting() {
        let lower = DatabaseSessions::default();
        let higher = DatabaseSessions::default();
        let mut ids = [
            iroh::SecretKey::generate().public(),
            iroh::SecretKey::generate().public(),
        ];
        ids.sort_by_key(std::string::ToString::to_string);
        let resource = DatabaseResourceDescriptor {
            kind: DatabaseKind::Sql,
            owner_subject: "owner".into(),
            application_id: "app".into(),
            database_id: "db".into(),
        };
        let lower_outbound = lower.outbound(ids[1], &resource).await;
        let session = higher.session(ids[0], &resource);
        // Hold the exact outbound seam: serial acquired, token not yet published.
        let higher_inbound = higher.inbound(ids[1], ids[0], &resource);
        let higher_outbound = SessionPermit {
            session: session.clone(),
            _guard: session.serial.clone().lock_owned().await,
            cancellation: CancellationToken::new(),
            outbound: true,
        };
        let lower_inbound = lower.inbound(ids[0], ids[1], &resource);
        tokio::pin!(higher_inbound, lower_inbound);
        poll_fn(|cx| {
            assert!(higher_inbound.as_mut().poll(cx).is_pending());
            assert!(lower_inbound.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        assert!(!higher_outbound.cancellation.is_cancelled());
        session
            .outbound
            .send_replace(Some(higher_outbound.cancellation.clone()));
        poll_fn(|cx| {
            assert!(higher_inbound.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        assert!(
            higher_outbound.cancellation.is_cancelled(),
            "registration must wake the inbound waiter and break the two-handshake cycle"
        );
        assert!(!lower_outbound.cancellation.is_cancelled());
        drop(higher_outbound);
        let higher_inbound = higher_inbound.await;
        drop(lower_outbound);
        drop(higher_inbound);
        drop(lower_inbound.await);
    }

    #[tokio::test]
    async fn simultaneous_sessions_preempt_only_the_higher_id_initiator() {
        let sessions = DatabaseSessions::default();
        let mut ids = [
            iroh::SecretKey::generate().public(),
            iroh::SecretKey::generate().public(),
        ];
        ids.sort_by_key(std::string::ToString::to_string);
        let resource = DatabaseResourceDescriptor {
            kind: DatabaseKind::Sql,
            owner_subject: "owner".into(),
            application_id: "app".into(),
            database_id: "db".into(),
        };
        let outgoing = sessions.outbound(ids[0], &resource).await;
        let incoming = sessions.inbound(ids[1], ids[0], &resource);
        tokio::pin!(incoming);
        tokio::select! {
            biased;
            _ = &mut incoming => panic!("inbound must wait for cancelled outbound"),
            () = outgoing.cancellation.cancelled() => {}
        }
        drop(outgoing);
        drop(incoming.await);
        let outgoing = sessions.outbound(ids[1], &resource).await;
        let incoming = sessions.inbound(ids[0], ids[1], &resource);
        tokio::pin!(incoming);
        tokio::select! {
            biased;
            _ = &mut incoming => panic!("higher-ID inbound must queue behind the active lower-ID outbound"),
            () = std::future::ready(()) => {}
        }
        assert!(!outgoing.cancellation.is_cancelled());
        drop(outgoing);
        drop(incoming.await);
    }
}

#[cfg(test)]
mod checkpoint_tests;
