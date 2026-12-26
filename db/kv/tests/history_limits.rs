#![cfg(feature = "sync")]

use std::{collections::VecDeque, io};

use ofdb_kv::{
    Database, SyncConfig, SyncError, SyncRole, SyncTransport,
    history::{Message, encode_frame},
};

struct Peer(VecDeque<Vec<u8>>);

#[allow(
    clippy::unused_async_trait_impl,
    reason = "the sync transport trait requires async methods"
)]
impl SyncTransport for Peer {
    type Error = io::Error;

    async fn send(&mut self, _: Vec<u8>) -> io::Result<()> {
        Ok(())
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.0
            .pop_front()
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    reason = "the public history exchange future is large"
)]
async fn rejects_trailing_data_in_a_peer_frame() {
    let config = SyncConfig::default();
    let mut hello = encode_frame(&Message::Hello { version: 5 }, config).expect("encode hello");
    hello.push(0);
    let result = Database::in_memory()
        .exchange_history(
            &mut Peer([hello].into()),
            SyncRole::Responder,
            config,
            || async { Ok(()) },
        )
        .await;
    assert!(matches!(result, Err(SyncError::InvalidFrame)), "{result:?}");
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    reason = "the public history exchange future is large"
)]
async fn applies_frame_and_item_limits_before_publication() {
    let database = Database::in_memory();
    for (config, frame) in [
        (
            SyncConfig {
                max_frame_bytes: 1,
                ..SyncConfig::default()
            },
            vec![0, 5],
        ),
        (
            SyncConfig {
                max_inventory_entries: 1,
                ..SyncConfig::default()
            },
            vec![1, 1, 2, 1, b'a', 1, b'b'],
        ),
    ] {
        let frames = if config.max_frame_bytes == 1 {
            VecDeque::from([frame])
        } else {
            VecDeque::from([vec![0, 5], frame])
        };
        let result = database
            .exchange_history(&mut Peer(frames), SyncRole::Responder, config, || async {
                Ok(())
            })
            .await;
        assert!(
            matches!(result, Err(SyncError::FrameTooLarge)),
            "{result:?}"
        );
    }
    let scanned = database.client().scan_all().await.expect("read database");
    assert_eq!(scanned, Vec::new());
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    reason = "the public history exchange future is large"
)]
async fn charges_each_frame_and_decoded_selection_to_the_session() {
    for (max_session_bytes, selection) in [(2, None), (16, Some(vec!["a".into()]))] {
        let config = SyncConfig {
            max_session_bytes,
            ..SyncConfig::default()
        };
        let frames = [Message::Hello { version: 5 }, Message::Selection(selection)]
            .into_iter()
            .map(|message| encode_frame(&message, config).expect("encode frame"))
            .collect();
        let result = Database::in_memory()
            .exchange_history(&mut Peer(frames), SyncRole::Responder, config, || async {
                Ok(())
            })
            .await;
        assert!(
            matches!(result, Err(SyncError::SessionTooLarge { .. })),
            "{result:?}"
        );
    }
}

#[cfg(feature = "redb")]
#[tokio::test]
#[allow(
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "one restart fixture covers interrupted publication and retry"
)]
async fn interrupted_batch_stays_committed_after_reopen_and_retry() {
    use std::time::Duration;
    use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
    use tokio::time::timeout;

    struct Channel(UnboundedSender<Vec<u8>>, UnboundedReceiver<Vec<u8>>);

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "the sync transport trait requires async methods"
    )]
    impl SyncTransport for Channel {
        type Error = io::Error;

        async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
            self.0
                .send(frame)
                .map_err(|_error| io::ErrorKind::BrokenPipe.into())
        }

        async fn receive(&mut self) -> io::Result<Vec<u8>> {
            self.1
                .recv()
                .await
                .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
        }
    }

    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("replica.redb");
    let source = Database::in_memory();
    for key in ["first", "second"] {
        source
            .client()
            .set(key, true, None)
            .await
            .expect("seed key");
    }
    let config = SyncConfig {
        max_snapshots_per_batch: 1,
        ..SyncConfig::default()
    };
    let mut target = Database::open(&path).expect("open destination");
    for interrupt in [true, false, false] {
        let (send_left, recv_left) = unbounded_channel();
        let (send_right, recv_right) = unbounded_channel();
        let (source_result, target_result) = timeout(Duration::from_secs(10), async {
            let mut admission_count = 0;
            tokio::join!(
                async {
                    source
                        .exchange_history(
                            &mut Channel(send_left, recv_right),
                            SyncRole::Initiator,
                            config,
                            || async { Ok(()) },
                        )
                        .await
                },
                async {
                    target
                        .exchange_history(
                            &mut Channel(send_right, recv_left),
                            SyncRole::Responder,
                            config,
                            || {
                                admission_count += 1;
                                let admit = !interrupt || admission_count == 1;
                                async move {
                                    if admit {
                                        Ok(())
                                    } else {
                                        Err("interrupted".into())
                                    }
                                }
                            },
                        )
                        .await
                }
            )
        })
        .await
        .expect("exchange completes");
        if interrupt {
            assert!(source_result.is_err());
            assert!(
                matches!(target_result, Err(SyncError::PreApply(_))),
                "{target_result:?}"
            );
        } else {
            source_result.expect("retry source");
            target_result.expect("retry destination");
            assert_eq!(
                target
                    .export_snapshots()
                    .await
                    .expect("export retained history"),
                source
                    .export_snapshots()
                    .await
                    .expect("export source history"),
                "retry must preserve exact history",
            );
        }
        drop(target);
        target = Database::open_existing(&path).expect("reopen destination");
        let received = target
            .client()
            .scan_all()
            .await
            .expect("read retained values");
        if interrupt {
            assert_eq!(received.len(), 1);
        } else {
            assert_eq!(
                received,
                source.client().scan_all().await.expect("read source")
            );
        }
    }
}
