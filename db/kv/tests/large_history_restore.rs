#![cfg(all(feature = "sync", feature = "redb"))]

use core::{future::ready, time::Duration};
use std::io;
use std::time::Instant;

use ofdb_kv::{Database, SyncConfig, SyncRole, SyncTransport};
use tokio::sync::mpsc;
use tokio::time::timeout;

struct Link {
    send: mpsc::Sender<Vec<u8>>,
    receive: mpsc::Receiver<Vec<u8>>,
}

impl SyncTransport for Link {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        if frame.len() > 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.send
            .send(frame)
            .await
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.receive
            .recv()
            .await
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

#[tokio::test]
async fn restore_more_than_65k_keys_including_tombstones() {
    let start = Instant::now();
    let directory = tempfile::tempdir().expect("test directory");
    let left = Database::open(directory.path().join("source.kv")).expect("open source");
    let right_path = directory.path().join("target.kv");
    let right = Database::open(&right_path).expect("open target");

    let client = left.client();
    for start_index in (0..65_540).step_by(256) {
        let mut tx = client.transaction().await.expect("write batch");
        for i in start_index..(start_index + 256).min(65_540) {
            let key = format!("key-{i:05}");
            tx.set(&key, true, None).await.expect("write key");
            if i % 16 == 0 {
                tx.delete(&key).await.expect("delete key");
            }
        }
        tx.commit().await.expect("commit batch");
    }
    eprintln!("Seeded 65,540 keys in {:?}", start.elapsed());
    let (left_out, right_in) = mpsc::channel(16);
    let (right_out, left_in) = mpsc::channel(16);
    let config = SyncConfig {
        max_frame_bytes: 1024 * 1024,
        ..SyncConfig::default()
    };
    let (left_result, right_result) = timeout(Duration::from_secs(120), async {
        tokio::join!(
            async {
                let mut link = Link {
                    send: left_out,
                    receive: left_in,
                };
                left.exchange_history(&mut link, SyncRole::Initiator, config, || ready(Ok(())))
                    .await
            },
            async {
                let mut link = Link {
                    send: right_out,
                    receive: right_in,
                };
                right
                    .exchange_history(&mut link, SyncRole::Responder, config, || ready(Ok(())))
                    .await
            },
        )
    })
    .await
    .expect("exchange completes");
    assert!(
        left_result.is_ok() && right_result.is_ok(),
        "left: {left_result:?}, right: {right_result:?}"
    );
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
    eprintln!("Restored in {:?}", start.elapsed());
}
