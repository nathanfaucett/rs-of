use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use ofdb_sql::history::SyncTransport;

use super::{AuthorizedTransport, PeerSync};
use crate::local_replication_authorizer::Access;

#[derive(Default)]
struct MemorySyncTransport {
    incoming: VecDeque<Vec<u8>>,
    outgoing: Vec<Vec<u8>>,
}
impl SyncTransport for MemorySyncTransport {
    type Error = io::Error;
    #[allow(
        clippy::unused_async_trait_impl,
        reason = "Trait requires async signature"
    )]
    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.incoming
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "no test frame"))
    }
    #[allow(
        clippy::unused_async_trait_impl,
        reason = "Trait requires async signature"
    )]
    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.outgoing.push(frame);
        Ok(())
    }
}

#[tokio::test]
async fn transport_checks_before_io_and_rechecks_after_receipt() {
    let checks = Arc::new(AtomicUsize::new(0));
    let received_checks = checks.clone();
    let mut transport = AuthorizedTransport {
        transport: MemorySyncTransport {
            incoming: VecDeque::from([vec![3]]),
            outgoing: vec![],
        },
        authorize: Arc::new(move || {
            let checks = received_checks.clone();
            Box::pin(async move {
                checks.fetch_add(1, Ordering::SeqCst);
                Access::Granted
            })
        }),
    };
    assert_eq!(
        transport.receive().await.expect("authorized receipt"),
        vec![3]
    );
    assert_eq!(checks.load(Ordering::SeqCst), 2);

    let checks = Arc::new(AtomicUsize::new(0));
    let send_checks = checks.clone();
    let mut transport = AuthorizedTransport {
        transport: MemorySyncTransport::default(),
        authorize: Arc::new(move || {
            let checks = send_checks.clone();
            Box::pin(async move {
                if checks.fetch_add(1, Ordering::SeqCst) == 0 {
                    Access::Granted
                } else {
                    Access::Denied
                }
            })
        }),
    };
    transport
        .send(vec![1])
        .await
        .expect("first operation allowed");
    assert_eq!(
        transport
            .send(vec![2])
            .await
            .expect_err("next send denied")
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(checks.load(Ordering::SeqCst), 2);
    assert_eq!(transport.transport.outgoing, [vec![1]]);
    let checks = Arc::new(AtomicUsize::new(0));
    let receipt_checks = checks.clone();
    let mut transport = AuthorizedTransport {
        transport: MemorySyncTransport {
            incoming: VecDeque::from([vec![3]]),
            outgoing: vec![],
        },
        authorize: Arc::new(move || {
            let checks = receipt_checks.clone();
            Box::pin(async move {
                if checks.fetch_add(1, Ordering::SeqCst) == 0 {
                    Access::Granted
                } else {
                    Access::Denied
                }
            })
        }),
    };
    assert_eq!(
        transport
            .receive()
            .await
            .expect_err("received bytes not authorized for use")
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(checks.load(Ordering::SeqCst), 2);
    assert!(transport.transport.incoming.is_empty());
}

#[tokio::test]
async fn cancellation_releases_pending_apply_authorization_without_a_timer() {
    let cancellation = tokio_util::sync::CancellationToken::new();
    let authorize = Arc::new(
        || -> std::pin::Pin<Box<dyn std::future::Future<Output = Access> + Send>> {
            Box::pin(std::future::pending())
        },
    );
    let task = tokio::spawn(super::check_apply(authorize, cancellation.clone()));
    cancellation.cancel();
    assert!(task.await.expect("join apply check").is_err());
}

#[test]
fn handshake_requires_one_database_kind_and_rejects_unknown_fields() {
    let mut handshake = serde_json::json!({
        "resource": { "owner_subject": "owner", "application_id": "app", "database_id": "id" },
        "deleted": false,
    });
    assert!(serde_json::from_value::<super::DatabaseSyncHandshake>(handshake.clone()).is_err());
    for (wire_kind, expected) in [
        ("sql", super::DatabaseKind::Sql),
        ("kv", super::DatabaseKind::Kv),
    ] {
        handshake["resource"]["kind"] = wire_kind.into();
        let decoded = serde_json::from_value::<super::DatabaseSyncHandshake>(handshake.clone())
            .expect("typed database handshake");
        assert_eq!(decoded.resource.kind, expected);
    }
    for invalid in ["database", "filesystem"] {
        handshake["resource"]["kind"] = invalid.into();
        assert!(serde_json::from_value::<super::DatabaseSyncHandshake>(handshake.clone()).is_err());
    }
    handshake["resource"]["kind"] = "sql".into();
    handshake["phase"] = "kv".into();
    assert!(serde_json::from_value::<super::DatabaseSyncHandshake>(handshake).is_err());
}

#[test]
fn a_paused_pass_that_did_not_advance_is_stalled() {
    let cases = [
        (true, Some(1), Some(1), PeerSync::Complete),
        (false, None, Some(1), PeerSync::Advanced),
        (false, Some(1), Some(2), PeerSync::Advanced),
        (false, Some(1), Some(1), PeerSync::Stalled),
        (false, None, None, PeerSync::Stalled),
    ];
    for (completed, before, after, expected) in cases {
        assert_eq!(
            PeerSync::of(completed, before.as_ref(), after.as_ref()),
            expected
        );
    }
}
