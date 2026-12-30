use super::{
    Config, Error, KvChanges, KvSnapshot, Message, SyncRole, SyncTransport, decode_frame,
    encode_frame, synchronize_selected_validated,
};
use kv_store::KvStore;

#[cfg(test)]
mod tests {
    use core::future::ready;
    use std::sync::atomic::{AtomicU64, Ordering};

    use btree::InMemoryBTree;
    use futures::{SinkExt, executor::block_on, join, stream::StreamExt};
    use futures_channel::mpsc;
    use kv_store::decode_document_id;
    use value::Value;

    use super::*;

    #[test]
    fn rejects_more_items_than_a_message_can_hold_during_decode() {
        let config = Config::default();
        for message in [
            Message::Keys {
                keys: vec![String::new(); config.max_inventory_entries + 1],
                more: false,
            },
            Message::Changes(vec![
                KvChanges {
                    id: Vec::new(),
                    changes: Vec::new(),
                };
                config.max_snapshots_per_batch + 1
            ]),
        ] {
            let frame = encode_frame(&message, config).expect("a small encoding");
            assert_eq!(decode_frame::<()>(&frame, config), Err(Error::InvalidFrame));
        }
    }

    fn test_timestamp_provider() -> uuid::Timestamp {
        static NEXT: AtomicU64 = AtomicU64::new(1);

        let millis = NEXT.fetch_add(1, Ordering::Relaxed);

        uuid::Timestamp::from_unix_time(
            1_700_000_000 + millis / 1_000,
            (millis % 1_000) as u32 * 1_000_000,
            0,
            0,
        )
    }

    /// A broad exchange without pre-apply, lock, or candidate checks.
    async fn synchronize<B, T>(
        store: &KvStore<B>,
        transport: &mut T,
        role: SyncRole,
        config: Config,
    ) -> Result<(), Error<T::Error>>
    where
        B: btree::BTree<Vec<u8>, Vec<u8>>,
        T: SyncTransport,
    {
        synchronize_selected_validated(
            store,
            &[kv_store::KvInvalidation::All],
            transport,
            role,
            config,
            || ready(Ok(())),
            (|| ready(Ok(())), None),
        )
        .await
    }

    struct Channel {
        sender: mpsc::UnboundedSender<Vec<u8>>,
        receiver: mpsc::UnboundedReceiver<Vec<u8>>,
    }

    impl SyncTransport for Channel {
        type Error = ();

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.receiver.next().await.ok_or(())
        }

        #[allow(
            clippy::map_err_ignore,
            reason = "the test transport intentionally maps send failure to unit"
        )]
        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            self.sender.send(frame).await.map_err(|_| ())
        }
    }

    struct FailOnSecondBatch {
        channel: Channel,
        successful_batches_remaining: usize,
    }

    impl SyncTransport for FailOnSecondBatch {
        type Error = ();

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.channel.receive().await
        }

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            let data = matches!(
                decode_frame::<()>(&frame, Config::default()).expect("valid frame"),
                Message::Snapshots(_) | Message::Changes(_)
            );
            if data && self.successful_batches_remaining == 0 {
                self.channel.sender.close_channel();
                return Err(());
            }
            if data {
                self.successful_batches_remaining -= 1;
            }
            self.channel.send(frame).await
        }
    }

    #[test]
    fn failed_received_batch_rolls_back_all_snapshots() {
        block_on(async {
            let source = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let mut tx = source.transaction().await.unwrap();
            Box::pin(tx.set("valid", Value::Blob(b"value".to_vec()), None))
                .await
                .unwrap();
            let (key, payload) = Box::pin(tx.export_snapshot("valid"))
                .await
                .unwrap()
                .unwrap();
            let snapshot = KvSnapshot { key, payload };
            tx.commit().await.unwrap();
            let mut raw = automerge::AutoCommit::load(&snapshot.payload).expect("snapshot");
            let snapshot = KvSnapshot {
                payload: raw.save_after(&[]),
                ..snapshot
            };
            let mut invalid = snapshot.clone();
            invalid.key.id = kv_store::encode_document_id(
                "invalid",
                decode_document_id(&snapshot.key.id).expect("document ID").1,
            );
            invalid.payload = vec![0xff];

            let (peer_sender, peer_receiver) = mpsc::unbounded();
            let (out_sender, mut out_receiver) = mpsc::unbounded();
            peer_sender
                .unbounded_send(
                    encode_frame(
                        &Message::Selection {
                            all: true,
                            limits: Config::default(),
                        },
                        Config::default(),
                    )
                    .unwrap(),
                )
                .unwrap();
            peer_sender
                .unbounded_send(
                    encode_frame(
                        &Message::Continue {
                            enabled: false,
                            point: None,
                        },
                        Config::default(),
                    )
                    .expect("resume offer"),
                )
                .expect("queue resume offer");
            let message = Message::Manifest {
                entries: vec![
                    super::super::KvManifest {
                        id: invalid.key.id.clone(),
                        head_digest: [0; 32],
                    },
                    super::super::KvManifest {
                        id: snapshot.key.id.clone(),
                        head_digest: [0; 32],
                    },
                ],
                more: false,
            };
            peer_sender
                .unbounded_send(encode_frame(&message, Config::default()).expect("manifest"))
                .expect("queue");
            peer_sender
                .unbounded_send(
                    encode_frame(
                        &Message::Snapshots(vec![snapshot, invalid]),
                        Config::default(),
                    )
                    .unwrap(),
                )
                .unwrap();
            let mut responder = Channel {
                sender: out_sender,
                receiver: peer_receiver,
            };
            let destination = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let result = Box::pin(synchronize(
                &destination,
                &mut responder,
                SyncRole::Responder,
                Config::default(),
            ))
            .await;
            assert!(matches!(result, Err(Error::InvalidFrame)));
            assert_eq!(
                decode_frame::<()>(&out_receiver.next().await.unwrap(), Config::default()).unwrap(),
                Message::Selection {
                    all: true,
                    limits: Config::default()
                }
            );
            let tx = destination.transaction().await.unwrap();
            assert_eq!(Box::pin(tx.get("valid", i64::MIN)).await.unwrap(), None);
            tx.rollback().await.unwrap();
        });
    }

    #[test]
    fn interrupted_later_snapshot_batch_preserves_completed_batch_and_source() {
        block_on(async {
            let source = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let destination = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let mut transaction = source.transaction().await.unwrap();
            Box::pin(transaction.set("first", Value::Blob(b"one".to_vec()), None))
                .await
                .unwrap();
            Box::pin(transaction.set("second", Value::Blob(b"two".to_vec()), None))
                .await
                .unwrap();
            transaction.commit().await.unwrap();

            let (initiator_sender, initiator_receiver) = mpsc::unbounded();
            let (responder_sender, responder_receiver) = mpsc::unbounded();
            let mut initiator = FailOnSecondBatch {
                channel: Channel {
                    sender: initiator_sender,
                    receiver: responder_receiver,
                },
                successful_batches_remaining: 1,
            };
            let mut responder = Channel {
                sender: responder_sender,
                receiver: initiator_receiver,
            };
            let config = Config {
                max_snapshots_per_batch: 1,
                ..Config::default()
            };

            let (initiator_result, responder_result) = join!(
                synchronize(&source, &mut initiator, SyncRole::Initiator, config),
                synchronize(&destination, &mut responder, SyncRole::Responder, config),
            );
            assert!(matches!(initiator_result, Err(Error::Transport(()))));
            assert!(matches!(responder_result, Err(Error::Transport(()))));

            let source_transaction = source.transaction().await.unwrap();
            let destination_transaction = destination.transaction().await.unwrap();
            let first_source = Box::pin(source_transaction.get("first", i64::MIN))
                .await
                .unwrap();
            let second_source = Box::pin(source_transaction.get("second", i64::MIN))
                .await
                .unwrap();
            let first_destination = Box::pin(destination_transaction.get("first", i64::MIN))
                .await
                .unwrap();
            let second_destination = Box::pin(destination_transaction.get("second", i64::MIN))
                .await
                .unwrap();
            assert!(first_source.is_some() && second_source.is_some());
            assert_ne!(first_destination.is_some(), second_destination.is_some());
            source_transaction.rollback().await.unwrap();
            destination_transaction.rollback().await.unwrap();
        });
    }

    #[test]
    fn exchanges_snapshots_in_both_directions_and_repeats_idempotently() {
        block_on(async {
            let left = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let right = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let mut tx = left.transaction().await.unwrap();
            Box::pin(tx.set("left", Value::Blob(b"L".to_vec()), None))
                .await
                .unwrap();
            Box::pin(tx.set("expired", Value::Blob(b"E".to_vec()), Some(5)))
                .await
                .unwrap();
            tx.commit().await.unwrap();

            let mut tx = right.transaction().await.unwrap();
            Box::pin(tx.set("right", Value::Blob(b"R".to_vec()), None))
                .await
                .unwrap();
            Box::pin(tx.set("deleted", Value::Blob(b"D".to_vec()), None))
                .await
                .unwrap();
            Box::pin(tx.delete("deleted")).await.unwrap();
            Box::pin(tx.set("recreated", Value::Blob(b"old".to_vec()), None))
                .await
                .unwrap();
            Box::pin(tx.delete("recreated")).await.unwrap();
            Box::pin(tx.set("recreated", Value::Blob(b"new".to_vec()), None))
                .await
                .unwrap();
            tx.commit().await.unwrap();

            for round in 0..2 {
                let (left_tx, left_rx) = mpsc::unbounded();
                let (right_tx, right_rx) = mpsc::unbounded();
                let mut initiator = Channel {
                    sender: left_tx,
                    receiver: right_rx,
                };
                let mut responder = Channel {
                    sender: right_tx,
                    receiver: left_rx,
                };
                let (a, b) = join!(
                    synchronize(
                        &left,
                        &mut initiator,
                        SyncRole::Initiator,
                        Config::default()
                    ),
                    synchronize(
                        &right,
                        &mut responder,
                        SyncRole::Responder,
                        Config::default()
                    )
                );
                a.unwrap();
                b.unwrap();
                if round == 0 {
                    let mut tx = left.transaction().await.unwrap();
                    Box::pin(tx.set("left", Value::Blob(b"updated".to_vec()), None))
                        .await
                        .unwrap();
                    tx.commit().await.unwrap();
                }
            }

            let tx = left.transaction().await.unwrap();
            assert_eq!(
                Box::pin(tx.get("right", i64::MIN)).await.unwrap(),
                Some(Value::Blob(b"R".to_vec()))
            );
            assert_eq!(Box::pin(tx.get("deleted", 0)).await.unwrap(), None);
            assert_eq!(
                Box::pin(tx.get("recreated", 0)).await.unwrap(),
                Some(Value::Blob(b"new".to_vec()))
            );
            assert_eq!(Box::pin(tx.get("expired", 5)).await.unwrap(), None);
            let snapshots = Box::pin(tx.export_snapshots()).await.unwrap();
            assert_eq!(snapshots.len(), 5);
            assert!(
                snapshots
                    .iter()
                    .all(|(key, _)| decode_document_id(&key.id).is_ok())
            );
            tx.rollback().await.unwrap();
            let tx = right.transaction().await.unwrap();
            assert_eq!(
                Box::pin(tx.get("left", i64::MIN)).await.unwrap(),
                Some(Value::Blob(b"updated".to_vec()))
            );
            assert_eq!(Box::pin(tx.get("deleted", 0)).await.unwrap(), None);
            assert_eq!(
                Box::pin(tx.get("recreated", 0)).await.unwrap(),
                Some(Value::Blob(b"new".to_vec()))
            );
            assert_eq!(Box::pin(tx.get("expired", 5)).await.unwrap(), None);
            assert_eq!(snapshots, Box::pin(tx.export_snapshots()).await.unwrap());
            tx.rollback().await.unwrap();
        });
    }

    #[test]
    fn dropped_transport_and_malformed_frames_fail_explicitly() {
        block_on(async {
            let store = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let (out_sender, _out_receiver) = mpsc::unbounded();
            let (closed_sender, closed_receiver) = mpsc::unbounded();
            drop(closed_sender);
            let mut dropped = Channel {
                sender: out_sender,
                receiver: closed_receiver,
            };
            assert!(matches!(
                Box::pin(synchronize(
                    &store,
                    &mut dropped,
                    SyncRole::Responder,
                    Config::default()
                ))
                .await,
                Err(Error::Transport(()))
            ));

            let (input_sender, input_receiver) = mpsc::unbounded();
            let (out_sender, _out_receiver) = mpsc::unbounded();
            input_sender.unbounded_send(vec![0xff]).unwrap();
            let mut malformed = Channel {
                sender: out_sender,
                receiver: input_receiver,
            };
            assert!(matches!(
                Box::pin(synchronize(
                    &store,
                    &mut malformed,
                    SyncRole::Responder,
                    Config::default()
                ))
                .await,
                Err(Error::InvalidFrame)
            ));

            let (input_sender, input_receiver) = mpsc::unbounded();
            let (out_sender, _out_receiver) = mpsc::unbounded();
            let hello = encode_frame(
                &Message::Selection {
                    all: true,
                    limits: Config::default(),
                },
                Config::default(),
            )
            .unwrap();
            input_sender.unbounded_send(hello.clone()).unwrap();
            input_sender.unbounded_send(hello).unwrap();
            let mut duplicate_control = Channel {
                sender: out_sender,
                receiver: input_receiver,
            };
            assert!(matches!(
                Box::pin(synchronize(
                    &store,
                    &mut duplicate_control,
                    SyncRole::Responder,
                    Config::default()
                ))
                .await,
                Err(Error::UnexpectedMessage)
            ));

            let (input_sender, input_receiver) = mpsc::unbounded();
            let (out_sender, _out_receiver) = mpsc::unbounded();
            for message in [
                Message::Selection {
                    all: true,
                    limits: Config::default(),
                },
                Message::End,
                Message::End,
            ] {
                input_sender
                    .unbounded_send(encode_frame(&message, Config::default()).unwrap())
                    .unwrap();
            }
            let mut duplicate_end = Channel {
                sender: out_sender,
                receiver: input_receiver,
            };
            assert!(matches!(
                Box::pin(synchronize(
                    &store,
                    &mut duplicate_end,
                    SyncRole::Responder,
                    Config::default()
                ))
                .await,
                Err(Error::UnexpectedMessage)
            ));
        });
    }

    #[test]
    fn reconnect_splits_one_documents_inventory() {
        block_on(async {
            let left = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let right = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let mut tx = left.transaction().await.expect("open transaction");
            for i in 0..64 {
                Box::pin(tx.set("key", Value::Blob(vec![i]), None))
                    .await
                    .expect("write history");
            }
            let snapshot = Box::pin(tx.export_snapshot("key"))
                .await
                .expect("export")
                .expect("key");
            tx.commit().await.expect("commit history");
            let mut dest = right.transaction().await.expect("open replica");
            Box::pin(dest.import_snapshot(snapshot))
                .await
                .expect("seed replica");
            dest.commit().await.expect("commit replica");
            let (left_tx, left_rx) = mpsc::unbounded();
            let (right_tx, right_rx) = mpsc::unbounded();
            let mut initiator = FailOnSecondBatch {
                channel: Channel {
                    sender: left_tx,
                    receiver: right_rx,
                },
                successful_batches_remaining: 0,
            };
            let mut responder = FailOnSecondBatch {
                channel: Channel {
                    sender: right_tx,
                    receiver: left_rx,
                },
                successful_batches_remaining: 0,
            };
            let config = Config {
                max_frame_bytes: 512,
                max_inventory_entries: 1,
                ..Config::default()
            };
            let (a, b) = join!(
                async {
                    let result = Box::pin(synchronize(
                        &left,
                        &mut initiator,
                        SyncRole::Initiator,
                        config,
                    ))
                    .await;
                    drop(initiator);
                    result
                },
                Box::pin(synchronize(
                    &right,
                    &mut responder,
                    SyncRole::Responder,
                    config
                )),
            );
            a.expect("bounded sender inventory");
            b.expect("bounded receiver inventory");
        });
    }

    #[test]
    fn empty_peers_complete_a_session() {
        block_on(async {
            let left = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let right = KvStore::new(InMemoryBTree::new(), test_timestamp_provider);
            let (left_tx, left_rx) = mpsc::unbounded();
            let (right_tx, right_rx) = mpsc::unbounded();
            let mut initiator = Channel {
                sender: left_tx,
                receiver: right_rx,
            };
            let mut responder = Channel {
                sender: right_tx,
                receiver: left_rx,
            };
            let (a, b) = join!(
                synchronize(
                    &left,
                    &mut initiator,
                    SyncRole::Initiator,
                    Config::default()
                ),
                synchronize(
                    &right,
                    &mut responder,
                    SyncRole::Responder,
                    Config::default()
                )
            );
            a.unwrap();
            b.unwrap();
        });
    }
}

#[cfg(test)]
mod continuations {
    use std::{io, time::Duration};

    use automerge::AutoCommit;
    use tokio::{sync::mpsc, time::timeout};
    use uuid::Uuid;

    use crate::{
        Database, KvInvalidation, SyncError, Value,
        history::{Config, KvHeads, Message, SyncRole, SyncTransport, decode_frame, encode_frame},
    };

    struct Link {
        send: mpsc::Sender<Vec<u8>>,
        receive: mpsc::Receiver<Vec<u8>>,
        ceiling: usize,
        fragments: usize,
        fail_after_stage: bool,
        replace_after_manifest: Option<Database>,
        frontier: Option<Vec<KvHeads>>,
        requested_recovery: bool,
    }

    impl SyncTransport for Link {
        type Error = io::Error;

        async fn receive(&mut self) -> io::Result<Vec<u8>> {
            self.receive
                .recv()
                .await
                .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
        }

        async fn send(&mut self, mut frame: Vec<u8>) -> io::Result<()> {
            assert!(frame.len() <= self.ceiling);
            if self.fail_after_stage && self.fragments > 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if frame.first() == Some(&super::super::protocol::MORE) {
                self.fragments += 1;
            }
            let message = decode_frame::<io::Error>(&frame, Config::default());
            if matches!(message, Ok(Message::Heads(_)))
                && let Some(frontier) = self.frontier.take()
            {
                frame = encode_frame(&Message::Heads(frontier), Config::default())
                    .expect("test frontier fits in one frame");
            }
            self.requested_recovery |= matches!(message, Ok(Message::Recover));
            let manifest = matches!(message,
                Ok(Message::Manifest { entries, .. }) if !entries.is_empty()
            );
            if manifest && let Some(database) = self.replace_after_manifest.take() {
                let client = database.client();
                client.delete("key").await.expect("delete during export");
                client
                    .set("key", "replacement", None)
                    .await
                    .expect("recreate");
            }
            self.send
                .send(frame)
                .await
                .map_err(|_error| io::ErrorKind::BrokenPipe.into())
        }
    }

    async fn exchange(
        left: &Database,
        right: &Database,
        left_work: &[KvInvalidation],
        right_work: &[KvInvalidation],
        ceiling: usize,
        replace: Option<Database>,
    ) -> Result<usize, SyncError<io::Error>> {
        let (a, c) = mpsc::channel(1);
        let (b, d) = mpsc::channel(1);
        let (result, other) = timeout(Duration::from_secs(10), async {
            tokio::join!(
                async {
                    let mut link = Link {
                        send: a,
                        receive: d,
                        ceiling,
                        fragments: 0,
                        fail_after_stage: false,
                        replace_after_manifest: replace,
                        frontier: None,
                        requested_recovery: false,
                    };
                    Box::pin(left.exchange_history_selected(
                        &mut link,
                        SyncRole::Initiator,
                        Config {
                            max_frame_bytes: ceiling,
                            ..Config::default()
                        },
                        left_work,
                        || async { Ok(()) },
                    ))
                    .await
                    .map(|()| link.fragments)
                },
                async {
                    let mut link = Link {
                        send: b,
                        receive: c,
                        ceiling,
                        fragments: 0,
                        fail_after_stage: false,
                        replace_after_manifest: None,
                        frontier: None,
                        requested_recovery: false,
                    };
                    Box::pin(right.exchange_history_selected(
                        &mut link,
                        SyncRole::Responder,
                        Config {
                            max_frame_bytes: ceiling,
                            ..Config::default()
                        },
                        right_work,
                        || async { Ok(()) },
                    ))
                    .await
                }
            )
        })
        .await
        .expect("bounded exchange completes");
        other?;
        result
    }

    fn generation(key: String) -> KvInvalidation {
        KvInvalidation::Generation {
            key,
            generation: Uuid::nil(),
        }
    }

    #[tokio::test]
    async fn adjacent_frame_limits_deliver_edits_and_large_selected_lists() {
        for ceiling in [511, 512, 513, 4_121, 4_122, 4_123] {
            let source = Database::in_memory();
            let replica = Database::in_memory();
            let client = source.client();
            client.set("key", true, None).await.expect("one edit");
            exchange(
                &source,
                &replica,
                &[KvInvalidation::All],
                &[],
                ceiling,
                None,
            )
            .await
            .expect("single edit fits");

            for index in 0..130 {
                client
                    .set("key", i64::from(index), None)
                    .await
                    .expect("offline edit");
            }
            let work = (0..128)
                .map(|index| generation(format!("record-{index:03}-selected")))
                .chain([generation("key".into())])
                .collect::<Vec<_>>();
            let fragments = exchange(&source, &replica, &work, &[], ceiling, None)
                .await
                .expect("missed history crosses frame boundaries");
            assert!(fragments > 0, "history exceeded the frame limit");
            assert_eq!(
                replica.client().get("key").await.expect("final value"),
                Some(Value::Integer(129))
            );
            let restored = Database::in_memory();
            let fragments = exchange(&source, &restored, &work, &[], ceiling, None)
                .await
                .expect("a full snapshot crosses the same frame boundaries");
            assert!(fragments > 0);
            assert_eq!(
                source.export_snapshots().await.expect("source"),
                restored.export_snapshots().await.expect("restored")
            );
        }
    }

    #[tokio::test]
    async fn interruption_after_a_staged_fragment_leaves_no_visible_value() {
        let source = Database::in_memory();
        let replica = Database::in_memory();
        let value = Value::Text("snapshot".repeat(256));
        source
            .client()
            .set("key", value.clone(), None)
            .await
            .expect("seed");
        let (a, c) = mpsc::channel(1);
        let (b, d) = mpsc::channel(1);
        let config = Config {
            max_frame_bytes: 512,
            ..Config::default()
        };
        let (sent, received) = timeout(Duration::from_secs(10), async {
            tokio::join!(
                async {
                    let mut link = Link {
                        send: a,
                        receive: d,
                        ceiling: 512,
                        fragments: 0,
                        fail_after_stage: true,
                        replace_after_manifest: None,
                        frontier: None,
                        requested_recovery: false,
                    };
                    let result = Box::pin(source.exchange_history(
                        &mut link,
                        SyncRole::Initiator,
                        config,
                        || async { Ok(()) },
                    ))
                    .await;
                    assert_eq!(link.fragments, 1);
                    result
                },
                async {
                    let mut link = Link {
                        send: b,
                        receive: c,
                        ceiling: 512,
                        fragments: 0,
                        fail_after_stage: false,
                        replace_after_manifest: None,
                        frontier: None,
                        requested_recovery: false,
                    };
                    Box::pin(replica.exchange_history(
                        &mut link,
                        SyncRole::Responder,
                        config,
                        || async { Ok(()) },
                    ))
                    .await
                },
            )
        })
        .await
        .expect("the fresh transport closes");
        assert!(matches!(sent, Err(SyncError::Transport(_))));
        assert!(matches!(received, Err(SyncError::Transport(_))));
        assert_eq!(
            replica.client().get("key").await.expect("no partial apply"),
            None
        );
        assert_eq!(
            source.client().get("key").await.expect("source retained"),
            Some(value)
        );
    }

    #[tokio::test]
    async fn dependency_gap_recovers_the_complete_delta_batch() {
        let source = Database::in_memory();
        let replica = Database::in_memory();
        let client = source.client();
        for key in ["a", "b"] {
            client.set(key, 1_i64, None).await.expect("seed");
        }
        exchange(&source, &replica, &[KvInvalidation::All], &[], 512, None)
            .await
            .expect("start from shared history");
        for key in ["a", "b"] {
            client.set(key, 2_i64, None).await.expect("missed edit");
        }
        let frontier = source
            .export_snapshots()
            .await
            .expect("frontiers")
            .into_iter()
            .map(|snapshot| KvHeads {
                id: snapshot.key.id,
                heads: AutoCommit::load(&snapshot.payload)
                    .expect("snapshot")
                    .get_heads()
                    .into_iter()
                    .map(|hash| hash.0)
                    .collect(),
            })
            .collect::<Vec<_>>();
        for key in ["a", "b"] {
            client.set(key, 3_i64, None).await.expect("latest edit");
        }
        let config = Config {
            max_frame_bytes: 512,
            ..Config::default()
        };
        let (a, c) = mpsc::channel(1);
        let (b, d) = mpsc::channel(1);
        let mut initiator = Link {
            send: a,
            receive: d,
            ceiling: 512,
            fragments: 0,
            fail_after_stage: false,
            replace_after_manifest: None,
            frontier: None,
            requested_recovery: false,
        };
        let mut responder = Link {
            send: b,
            receive: c,
            ceiling: 512,
            fragments: 0,
            fail_after_stage: false,
            replace_after_manifest: None,
            frontier: Some(frontier),
            requested_recovery: false,
        };
        timeout(Duration::from_secs(10), async {
            tokio::try_join!(
                Box::pin(source.exchange_history(
                    &mut initiator,
                    SyncRole::Initiator,
                    config,
                    || async { Ok(()) }
                )),
                Box::pin(replica.exchange_history(
                    &mut responder,
                    SyncRole::Responder,
                    config,
                    || async { Ok(()) }
                )),
            )
        })
        .await
        .expect("recovery completes")
        .expect("complete delta batch recovers");
        assert!(responder.requested_recovery);
        assert_eq!(
            source.export_snapshots().await.expect("source"),
            replica.export_snapshots().await.expect("replica")
        );
    }

    #[tokio::test]
    async fn recreation_after_discovery_exports_the_new_generation() {
        let source = Database::in_memory();
        let replica = Database::in_memory();
        source
            .client()
            .set("key", "initial", None)
            .await
            .expect("seed key");
        exchange(&source, &replica, &[KvInvalidation::All], &[], 512, None)
            .await
            .expect("initial exchange");
        source
            .client()
            .set("key", "pending edit", None)
            .await
            .expect("edit key");
        exchange(
            &source,
            &replica,
            &[KvInvalidation::All],
            &[],
            512,
            Some(source.clone_shared()),
        )
        .await
        .expect("export captured the new generation");
        assert_eq!(
            replica.client().get("key").await.expect("new generation"),
            Some(Value::Text("replacement".into()))
        );
    }
}
