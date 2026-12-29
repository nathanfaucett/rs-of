use btree::BTree;
use kv_store::{KvStore, MAX_KEY_BYTES, decode_document_id};
use sha2::{Digest, Sha256};

use super::{
    Error, Message, SyncRole, SyncTransport, discovery::exchange_pair, frames::Exchange,
    protocol::ResumePoint, transfer::storage_error,
};

pub struct Progress {
    enabled: bool,
    point: Option<ResumePoint>,
}

impl Progress {
    pub async fn begin<B, T>(
        store: &KvStore<B>,
        exchange: &mut Exchange<'_, T>,
        role: SyncRole,
        broad: bool,
    ) -> Result<Self, Error<T::Error>>
    where
        B: BTree<Vec<u8>, Vec<u8>>,
        T: SyncTransport,
    {
        let Some(state) = exchange.transport.continuation().filter(|_| broad) else {
            if broad {
                let _ = offer(exchange, role, false, None).await?;
            }
            return Ok(Self {
                enabled: false,
                point: None,
            });
        };
        let local = state.point.clone();
        let remote = offer(exchange, role, true, local.clone()).await?;
        let Some(remote) = remote else {
            return Ok(Self {
                enabled: false,
                point: None,
            });
        };
        if let Some(state) = exchange.transport.continuation() {
            state.point = None;
        }
        let mut progress = Self {
            enabled: true,
            point: None,
        };
        if let (Some(local), Some(remote)) = (local, remote) {
            let expected = if local.through <= remote.through {
                local
            } else {
                remote
            };
            if expected.through.len() > MAX_KEY_BYTES {
                return Err(Error::InvalidFrame);
            }
            let digest = digest_range(store, exchange, None, &expected.through, [0; 32]).await?;
            let valid = digest == expected.digest;
            let peer = exchange_pair(exchange, role, &Message::RangeReceipt(digest)).await?;
            if valid && peer == Message::RangeReceipt(digest) {
                if let Some(state) = exchange.transport.continuation() {
                    state.point = Some(expected.clone());
                }
                progress.point = Some(expected);
            }
        }
        Ok(progress)
    }

    pub fn after(&self) -> Option<&str> {
        self.point.as_ref().map(|point| point.through.as_str())
    }

    pub async fn finish_range<B, T>(
        &mut self,
        store: &KvStore<B>,
        exchange: &mut Exchange<'_, T>,
        role: SyncRole,
        end: Option<&str>,
    ) -> Result<(), Error<T::Error>>
    where
        B: BTree<Vec<u8>, Vec<u8>>,
        T: SyncTransport,
    {
        let Some(end) = end.filter(|_| self.enabled) else {
            return Ok(());
        };
        let digest = digest_range(
            store,
            exchange,
            self.after(),
            end,
            self.point.as_ref().map_or([0; 32], |point| point.digest),
        )
        .await?;
        let Message::RangeReceipt(peer) =
            exchange_pair(exchange, role, &Message::RangeReceipt(digest)).await?
        else {
            return Err(Error::UnexpectedMessage);
        };
        if peer == digest {
            let point = ResumePoint {
                through: end.to_owned(),
                digest,
            };
            if let Some(state) = exchange.transport.continuation() {
                state.point = Some(point.clone());
            }
            self.point = Some(point);
        } else {
            self.enabled = false;
        }
        Ok(())
    }

    pub fn finish<T: SyncTransport>(&self, exchange: &mut Exchange<'_, T>) {
        if let Some(state) = exchange.transport.continuation() {
            state.point = None;
        }
    }
}

async fn offer<T: SyncTransport>(
    exchange: &mut Exchange<'_, T>,
    role: SyncRole,
    enabled: bool,
    point: Option<ResumePoint>,
) -> Result<Option<Option<ResumePoint>>, Error<T::Error>> {
    let Message::Continue { enabled, point } =
        exchange_pair(exchange, role, &Message::Continue { enabled, point }).await?
    else {
        return Err(Error::UnexpectedMessage);
    };
    Ok(enabled.then_some(point))
}

async fn digest_range<B, T>(
    store: &KvStore<B>,
    exchange: &Exchange<'_, T>,
    start: Option<&str>,
    end: &str,
    mut digest: [u8; 32],
) -> Result<[u8; 32], Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
{
    let snapshot = store.read_snapshot().await.map_err(storage_error)?;
    let config = exchange.config;
    let mut after = start.map(str::to_owned);
    loop {
        let page = snapshot
            .summaries(
                None,
                after.as_deref(),
                config.max_inventory_entries,
                config.max_inventory_bytes.min(config.max_session_bytes / 4),
            )
            .await
            .map_err(storage_error)?;
        if page.is_empty() {
            return Ok(digest);
        }
        for item in page {
            let (key, _) = decode_document_id(&item.id).map_err(storage_error)?;
            if key.as_str() > end {
                return Ok(digest);
            }
            let mut hash = Sha256::new();
            hash.update(digest);
            hash.update(&item.id);
            hash.update(item.head_digest);
            digest = hash.finalize().into();
            if key == end {
                return Ok(digest);
            }
            after = Some(key);
        }
    }
}
