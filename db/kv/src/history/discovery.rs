use core::ops::Bound;
use std::collections::{BTreeMap, BTreeSet};

use btree::BTree;
use kv_store::{KvStore, MAX_KEY_BYTES, decode_document_id};

use super::{
    Error, KvManifest, Message, SyncRole, SyncTransport,
    frames::{Exchange, allocated},
    transfer::storage_error,
};

pub type Manifest = BTreeMap<String, KvManifest>;

pub struct KeyRange {
    pub local: Manifest,
    pub remote: Manifest,
}

pub struct Discovery<'a> {
    selection: Option<BTreeSet<&'a str>>,
    pub after: Option<String>,
}

impl<'a> Discovery<'a> {
    pub const fn new(selection: Option<BTreeSet<&'a str>>) -> Self {
        Self {
            selection,
            after: None,
        }
    }

    pub async fn next<B, T>(
        &mut self,
        store: &KvStore<B>,
        exchange: &mut Exchange<'_, T>,
        role: SyncRole,
    ) -> Result<Option<KeyRange>, Error<T::Error>>
    where
        B: BTree<Vec<u8>, Vec<u8>>,
        T: SyncTransport,
    {
        let limits = exchange.config;
        // Keep both peers' pages, decoded keys and their map entries within the working budget.
        let page_bytes = limits.max_inventory_bytes.min(limits.max_session_bytes / 4);
        let limit = limits.max_inventory_entries;
        let selection = match &self.selection {
            Some(selected) => {
                let start = self
                    .after
                    .as_deref()
                    .map_or(Bound::Unbounded, Bound::Excluded);
                let local = key_page(
                    selected.range::<str, _>((start, Bound::Unbounded)).copied(),
                    limit,
                    page_bytes,
                )?;
                let Message::Keys(remote) =
                    exchange_pair(exchange, role, &Message::Keys(local.clone())).await?
                else {
                    return Err(Error::UnexpectedMessage);
                };
                validate_keys(&remote, self.after.as_deref(), limit, page_bytes)?;
                let Some(end) = page_end(local.last(), remote.last()).cloned() else {
                    return Ok(None);
                };
                let keys = local
                    .into_iter()
                    .chain(remote)
                    .filter(|key| key <= &end)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>();
                self.after = Some(end);
                Some(keys)
            }
            None => None,
        };
        let page = store.read_snapshot().await.map_err(storage_error)?;
        let items = page
            .summaries(
                selection.as_deref(),
                if selection.is_none() {
                    self.after.as_deref()
                } else {
                    None
                },
                if let Some(keys) = &selection {
                    keys.len()
                } else {
                    limit
                },
                page_bytes,
            )
            .await
            .map_err(storage_error)?;
        drop(page);
        let items = items
            .into_iter()
            .map(|item| KvManifest {
                id: item.id,
                head_digest: item.head_digest,
            })
            .collect::<Vec<_>>();
        let Message::Manifest(remote) =
            exchange_pair(exchange, role, &Message::Manifest(items.clone())).await?
        else {
            return Err(Error::UnexpectedMessage);
        };
        let mut local = manifest(
            items,
            self.after.as_deref(),
            selection.as_deref(),
            limit,
            page_bytes,
        )?;
        let mut remote = manifest(
            remote,
            self.after.as_deref(),
            selection.as_deref(),
            limit,
            page_bytes,
        )?;
        if selection.is_none() {
            let Some(end) = page_end(
                local.last_key_value().map(|(key, _)| key),
                remote.last_key_value().map(|(key, _)| key),
            )
            .cloned() else {
                return Ok(None);
            };
            local.retain(|key, _| key <= &end);
            remote.retain(|key, _| key <= &end);
            self.after = Some(end);
        }
        Ok(Some(KeyRange { local, remote }))
    }
}

fn page_end<'a>(local: Option<&'a String>, remote: Option<&'a String>) -> Option<&'a String> {
    match (local, remote) {
        (Some(local), Some(remote)) => Some(local.min(remote)),
        (local, remote) => local.or(remote),
    }
}

fn key_page<'a, E>(
    keys: impl Iterator<Item = &'a str>,
    limit: usize,
    max: usize,
) -> Result<Vec<String>, Error<E>> {
    let mut selected = Vec::new();
    let mut bytes = 0usize;
    for key in keys.take(limit) {
        if key.len() > MAX_KEY_BYTES {
            return Err(Error::Capacity {
                item: "key bytes",
                max: MAX_KEY_BYTES,
            });
        }
        bytes += selection_cost(key);
        if bytes > max / 4 {
            if selected.is_empty() {
                return Err(Error::Capacity {
                    item: "selection page bytes",
                    max: max / 4,
                });
            }
            break;
        }
        selected.push(key.to_owned());
    }
    Ok(selected)
}

const fn selection_cost(key: &str) -> usize {
    size_of::<KvManifest>() + key.len() * 2 + 18
}

fn validate_keys<E>(
    keys: &Vec<String>,
    after: Option<&str>,
    limit: usize,
    max: usize,
) -> Result<(), Error<E>> {
    if keys.len() > limit
        || keys.iter().map(|key| selection_cost(key)).sum::<usize>() > max / 4
        || allocated(keys, String::capacity) > max
        || keys.iter().any(|key| key.len() > MAX_KEY_BYTES)
        || keys.windows(2).any(|pair| pair[0] >= pair[1])
        || keys
            .first()
            .is_some_and(|key| after.is_some_and(|after| key.as_str() <= after))
    {
        return Err(Error::InvalidFrame);
    }
    Ok(())
}

fn manifest<E>(
    items: Vec<KvManifest>,
    after: Option<&str>,
    selection: Option<&[String]>,
    limit: usize,
    max: usize,
) -> Result<Manifest, Error<E>> {
    if items.len() > selection.map_or(limit, <[String]>::len)
        || allocated(&items, |item| item.id.capacity()) > max
    {
        return Err(Error::Capacity {
            item: "summary page",
            max,
        });
    }
    let mut result = Manifest::new();
    for item in items {
        let (key, _) = decode_document_id(&item.id).map_err(|_error| Error::InvalidFrame)?;
        if key.len() > MAX_KEY_BYTES
            || match selection {
                Some(keys) => keys.binary_search(&key).is_err(),
                None => after.is_some_and(|after| key.as_str() <= after),
            }
            || result
                .last_key_value()
                .is_some_and(|(last, _)| last >= &key)
        {
            return Err(Error::InvalidFrame);
        }
        result.insert(key, item);
    }
    Ok(result)
}

pub async fn exchange_pair<T: SyncTransport>(
    exchange: &mut Exchange<'_, T>,
    role: SyncRole,
    message: &Message,
) -> Result<Message, Error<T::Error>> {
    match role {
        SyncRole::Initiator => {
            exchange.send(message).await?;
            exchange.receive().await
        }
        SyncRole::Responder => {
            let remote = exchange.receive().await?;
            exchange.send(message).await?;
            Ok(remote)
        }
    }
}
