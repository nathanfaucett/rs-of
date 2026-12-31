#![allow(dead_code, reason = "shared between sync_capacity test and example")]

use core::{
    future::ready,
    pin::Pin,
    sync::atomic::{AtomicU64, Ordering},
};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use ofdb_sql::history::{
    MAX_MESSAGE_BYTES, SyncMessage, SyncReceiver, SyncSender, SyncTransport, decode_frame,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

#[allow(
    clippy::struct_field_names,
    reason = "metric fields are explicitly denominated in bytes"
)]
#[derive(Default)]
pub struct Metrics {
    sent_bytes: AtomicU64,
    received_bytes: AtomicU64,
    max_frame_bytes: AtomicU64,
    manifest_wire_bytes: AtomicU64,
    stage_peak_bytes: AtomicU64,
}

impl Metrics {
    pub fn sample_stage(&self, replica_dir: &Path) {
        let bytes = open_tmpfile_stats(replica_dir).0;
        self.stage_peak_bytes.fetch_max(bytes, Ordering::Relaxed);
    }

    pub fn sent_bytes(&self) -> u64 {
        self.sent_bytes.load(Ordering::Relaxed)
    }

    pub fn received_bytes(&self) -> u64 {
        self.received_bytes.load(Ordering::Relaxed)
    }

    pub fn wire_bytes(&self) -> u64 {
        self.sent_bytes().saturating_add(self.received_bytes())
    }

    pub fn max_frame_bytes(&self) -> u64 {
        self.max_frame_bytes.load(Ordering::Relaxed)
    }

    pub fn manifest_wire_bytes(&self) -> u64 {
        self.manifest_wire_bytes.load(Ordering::Relaxed)
    }

    pub fn stage_peak(&self) -> u64 {
        self.stage_peak_bytes.load(Ordering::Relaxed)
    }
}

pub struct MeasuredTransport {
    sender: MeasuredSender,
    receiver: MeasuredReceiver,
}

impl MeasuredTransport {
    pub fn pair(left_dir: &Path, right_dir: &Path) -> (Self, Arc<Metrics>, Self, Arc<Metrics>) {
        let (tx_lr, rx_lr) = unbounded_channel();
        let (tx_rl, rx_rl) = unbounded_channel();
        let left_metrics = Arc::new(Metrics::default());
        let right_metrics = Arc::new(Metrics::default());
        (
            Self {
                sender: MeasuredSender {
                    tx: tx_lr,
                    metrics: Arc::clone(&left_metrics),
                },
                receiver: MeasuredReceiver {
                    rx: rx_rl,
                    replica_dir: left_dir.canonicalize().expect("canonical left dir"),
                    metrics: Arc::clone(&left_metrics),
                },
            },
            left_metrics,
            Self {
                sender: MeasuredSender {
                    tx: tx_rl,
                    metrics: Arc::clone(&right_metrics),
                },
                receiver: MeasuredReceiver {
                    rx: rx_lr,
                    replica_dir: right_dir.canonicalize().expect("canonical right dir"),
                    metrics: Arc::clone(&right_metrics),
                },
            },
            right_metrics,
        )
    }
}

impl SyncTransport for MeasuredTransport {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.receiver.receive_frame().await
    }

    fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = io::Result<()>> {
        self.sender.send_frame(frame)
    }

    fn split_duplex(
        &mut self,
    ) -> Option<(
        &mut dyn SyncSender<Self::Error>,
        &mut dyn SyncReceiver<Self::Error>,
    )> {
        Some((&mut self.sender, &mut self.receiver))
    }
}

struct MeasuredSender {
    tx: UnboundedSender<Vec<u8>>,
    metrics: Arc<Metrics>,
}

impl SyncSender<io::Error> for MeasuredSender {
    fn send_frame<'a>(
        &'a mut self,
        frame: Vec<u8>,
    ) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>> {
        let len = frame.len() as u64;
        let is_discovery = matches!(
            decode_frame(&frame),
            Ok(SyncMessage::TableDictionary(_)
                | SyncMessage::TableRangeDigests { .. }
                | SyncMessage::RangeDigestsEnd { .. }
                | SyncMessage::RowSummaries(_)
                | SyncMessage::HeadAncestors(_))
        );
        let result = if frame.len() > MAX_MESSAGE_BYTES {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds MAX_MESSAGE_BYTES",
            ))
        } else {
            self.tx
                .send(frame)
                .map_err(|_error| io::Error::from(io::ErrorKind::BrokenPipe))
        };
        if result.is_ok() {
            if is_discovery {
                self.metrics
                    .manifest_wire_bytes
                    .fetch_add(len, Ordering::Relaxed);
            }
            self.metrics.sent_bytes.fetch_add(len, Ordering::Relaxed);
            self.metrics
                .max_frame_bytes
                .fetch_max(len, Ordering::Relaxed);
        }
        Box::pin(ready(result))
    }
}

struct MeasuredReceiver {
    rx: UnboundedReceiver<Vec<u8>>,
    replica_dir: PathBuf,
    metrics: Arc<Metrics>,
}

impl SyncReceiver<io::Error> for MeasuredReceiver {
    fn receive_frame<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + Send + 'a>> {
        Box::pin(async move {
            self.metrics.sample_stage(&self.replica_dir);
            let frame = self
                .rx
                .recv()
                .await
                .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
            self.metrics.sample_stage(&self.replica_dir);
            if frame.len() > MAX_MESSAGE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "frame exceeds MAX_MESSAGE_BYTES",
                ));
            }
            let len = frame.len() as u64;
            self.metrics
                .received_bytes
                .fetch_add(len, Ordering::Relaxed);
            self.metrics
                .max_frame_bytes
                .fetch_max(len, Ordering::Relaxed);
            Ok(frame)
        })
    }
}

pub fn open_tmpfile_stats(canonical_dir: &Path) -> (u64, usize) {
    let Ok(entries) = fs::read_dir("/proc/self/fd") else {
        return (0, 0);
    };
    let mut total_bytes = 0u64;
    let mut count = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(target) = fs::read_link(&path) else {
            continue;
        };
        if !target.starts_with(canonical_dir) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.nlink() == 0 {
            total_bytes = total_bytes.saturating_add(meta.len());
            count = count.saturating_add(1);
        }
    }
    (total_bytes, count)
}

pub fn read_proc_memory_kib() -> Option<(u64, u64)> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let mut rss = None;
    let mut hwm = None;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = rest.split_whitespace().next()?.parse().ok();
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            hwm = rest.split_whitespace().next()?.parse().ok();
        }
    }
    Some((rss?, hwm?))
}

pub fn ascii_payload(tag: &str, len: usize) -> String {
    const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    for byte in tag.bytes() {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0100_0000_01b3);
    }
    if state == 0 {
        state = 0x9e37_79b9_7f4a_7c15;
    }
    let mut out = String::with_capacity(len);
    out.push_str(tag);
    out.push(':');
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let idx = usize::from(u8::try_from(state % (ALPHABET.len() as u64)).expect("fits u8"));
        out.push(char::from(ALPHABET[idx]));
    }
    out.truncate(len);
    out
}
