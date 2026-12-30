#![cfg(all(feature = "sync", feature = "redb"))]

use core::{future::ready, time::Duration};
use std::io;

use ofdb_kv::{
    Database, SyncConfig, SyncError, SyncRole, SyncTransport,
    history::{Continuation, Message, decode_frame},
};
use tokio::{sync::mpsc, time::timeout};

#[derive(Clone, Copy, PartialEq)]
enum Cut {
    None,
    BeforeApply,
    AfterCommit,
    BeforeRangeReceipt,
}

struct Link<'a> {
    send: mpsc::Sender<Vec<u8>>,
    receive: mpsc::Receiver<Vec<u8>>,
    continuation: &'a mut Continuation,
    cut: Cut,
    sent_ranges: usize,
    first_manifest: Option<String>,
}

impl SyncTransport for Link<'_> {
    type Error = io::Error;

    fn continuation(&mut self) -> Option<&mut Continuation> {
        Some(self.continuation)
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        assert!(frame.len() <= ofdb_kv::MAX_SYNC_FRAME_BYTES);
        match decode_frame::<io::Error>(&frame, SyncConfig::default()) {
            Ok(Message::Manifest { entries: items, .. }) if self.first_manifest.is_none() => {
                if let Some(item) = items.first() {
                    // These fixtures use only ASCII keys and have no embedded NUL.
                    let (key, _) = item.id.split_at(item.id.len() - 18);
                    self.first_manifest =
                        Some(String::from_utf8(key.to_vec()).expect("fixture key"));
                }
            }
            Ok(Message::Snapshots(_)) if self.cut == Cut::BeforeApply && self.sent_ranges >= 1 => {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(Message::Applied) if self.cut == Cut::AfterCommit && self.sent_ranges >= 2 => {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(Message::RangeReceipt(_)) => {
                if self.cut == Cut::BeforeRangeReceipt && self.sent_ranges >= 2 {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                self.sent_ranges += 1;
            }
            _ => {}
        }
        self.send
            .send(frame)
            .await
            .map_err(|_error| io::ErrorKind::BrokenPipe.into())
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.receive
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    clippy::too_many_lines,
    clippy::significant_drop_tightening,
    reason = "one Redb workload owns the interrupted exchanges and consumes its writer on commit"
)]
async fn restore_more_than_65k_keys_including_tombstones() {
    let directory = tempfile::tempdir().expect("test directory");
    let left = Database::open(directory.path().join("source.kv")).expect("open source");
    let right_path = directory.path().join("target.kv");
    let right = Database::open(&right_path).expect("open target");

    let client = left.client();
    for start_index in (0..65_540).step_by(256) {
        let mut tx = client.transaction().await.expect("write batch");
        for index in start_index..(start_index + 256).min(65_540) {
            let key = format!("key-{index:05}");
            tx.set(&key, true, None).await.expect("write key");
            if index % 16 == 0 {
                tx.delete(&key).await.expect("delete key");
            }
        }
        tx.commit().await.expect("commit batch");
    }

    let mut left_state = Continuation::default();
    let mut right_state = Continuation::default();
    let config = SyncConfig {
        max_session_bytes: 128 * 1024,
        ..SyncConfig::default()
    };
    for cut in [
        Cut::BeforeApply,
        Cut::AfterCommit,
        Cut::BeforeRangeReceipt,
        Cut::None,
    ] {
        let (left_out, right_in) = mpsc::channel(1);
        let (right_out, left_in) = mpsc::channel(1);
        let previous = right_state.point.clone();
        let ((left_result, first_manifest), right_result) =
            timeout(Duration::from_secs(120), async {
                tokio::join!(
                    async {
                        let mut link = Link {
                            send: left_out,
                            receive: left_in,
                            continuation: &mut left_state,
                            cut: if cut == Cut::BeforeApply {
                                cut
                            } else {
                                Cut::None
                            },
                            sent_ranges: 0,
                            first_manifest: None,
                        };
                        let result = Box::pin(left.exchange_history(
                            &mut link,
                            SyncRole::Initiator,
                            config,
                            || ready(Ok(())),
                        ))
                        .await;
                        (result, link.first_manifest)
                    },
                    async {
                        let mut link = Link {
                            send: right_out,
                            receive: right_in,
                            continuation: &mut right_state,
                            cut: if cut == Cut::BeforeApply {
                                Cut::None
                            } else {
                                cut
                            },
                            sent_ranges: 0,
                            first_manifest: None,
                        };
                        Box::pin(right.exchange_history(
                            &mut link,
                            SyncRole::Responder,
                            config,
                            || ready(Ok(())),
                        ))
                        .await
                    },
                )
            })
            .await
            .expect("exchange completes");
        if cut == Cut::None {
            left_result.expect("source completes");
            right_result.expect("destination completes");
        } else {
            assert!(
                matches!(left_result, Err(SyncError::Transport(_))),
                "{left_result:?}"
            );
            assert!(
                matches!(right_result, Err(SyncError::Transport(_))),
                "{right_result:?}"
            );
        }
        if let Some(previous) = previous {
            assert!(
                first_manifest.expect("source announces the remaining keys") > previous.through,
                "reconnect did not send summaries for the acknowledged prefix"
            );
        }
        if cut != Cut::None {
            assert!(left_state.point.is_some());
            assert!(right_state.point.is_some());
        }
    }

    drop(right);
    let right = Database::open_existing(&right_path).expect("restore survives reopen");
    let mut after: Option<String> = None;
    let mut restored = 0;
    let mut tombstones = 0;
    loop {
        let page = right
            .read_page(after.as_deref(), 256)
            .await
            .expect("read restored page");
        let Some((last, _)) = page.last() else {
            break;
        };
        after = Some(last.clone());
        restored += page.len();
        tombstones += page.iter().filter(|(_, value)| value.is_none()).count();
    }
    assert_eq!((restored, tombstones), (65_540, 4_097));
}
