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
                let Some((keys, end)) =
                    selected_range(exchange, role, selected, self.after.as_deref(), page_bytes)
                        .await?
                else {
                    return Ok(None);
                };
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
                selection.as_ref().map_or(limit, Vec::len),
                page_bytes,
            )
            .await
            .map_err(storage_error)?;
        let local_more = if selection.is_none()
            && let Some(last) = items.last()
        {
            let (key, _) = decode_document_id(&last.id).map_err(storage_error)?;
            !page
                .summaries(None, Some(&key), 1, page_bytes.max(MAX_KEY_BYTES * 2 + 128))
                .await
                .map_err(storage_error)?
                .is_empty()
        } else {
            false
        };
        drop(page);
        let items = items
            .into_iter()
            .map(|item| KvManifest {
                id: item.id,
                head_digest: item.head_digest,
            })
            .collect::<Vec<_>>();
        let Message::Manifest {
            entries: remote,
            more: remote_more,
        } = exchange_pair(
            exchange,
            role,
            &Message::Manifest {
                entries: items.clone(),
                more: local_more,
            },
        )
        .await?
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
        if selection.is_some() && remote_more {
            return Err(Error::InvalidFrame);
        }
        if selection.is_none() {
            let Some(end) = page_end(
                (local.last_key_value().map(|(key, _)| key), local_more),
                (remote.last_key_value().map(|(key, _)| key), remote_more),
            )?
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

async fn selected_range<T: SyncTransport>(
    exchange: &mut Exchange<'_, T>,
    role: SyncRole,
    selected: &BTreeSet<&str>,
    after: Option<&str>,
    page_bytes: usize,
) -> Result<Option<(Vec<String>, String)>, Error<T::Error>> {
    let limit = exchange.config.max_inventory_entries;
    let start = after.map_or(Bound::Unbounded, Bound::Excluded);
    let (local, local_more) = key_page(
        selected.range::<str, _>((start, Bound::Unbounded)).copied(),
        limit,
        page_bytes,
    )?;
    let Message::Keys {
        keys: remote,
        more: remote_more,
    } = exchange_pair(
        exchange,
        role,
        &Message::Keys {
            keys: local.clone(),
            more: local_more,
        },
    )
    .await?
    else {
        return Err(Error::UnexpectedMessage);
    };
    validate_keys(&remote, after, limit, page_bytes)?;
    let Some(end) = page_end((local.last(), local_more), (remote.last(), remote_more))?.cloned()
    else {
        return Ok(None);
    };
    let keys = local
        .into_iter()
        .chain(remote)
        .filter(|key| key <= &end)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    Ok(Some((keys, end)))
}

fn page_end<'a, E>(
    (local, local_more): (Option<&'a String>, bool),
    (remote, remote_more): (Option<&'a String>, bool),
) -> Result<Option<&'a String>, Error<E>> {
    if (local_more && local.is_none()) || (remote_more && remote.is_none()) {
        return Err(Error::InvalidFrame);
    }
    // Only an unfinished page constrains the comparison. An exhausted peer has
    // confirmed that there are no further entries in its view of the range.
    Ok(match (local_more, remote_more) {
        (true, true) => local.min(remote),
        (true, false) => local,
        (false, true) => remote,
        (false, false) => local.max(remote),
    })
}

fn key_page<'a, E>(
    keys: impl Iterator<Item = &'a str>,
    limit: usize,
    max: usize,
) -> Result<(Vec<String>, bool), Error<E>> {
    let mut selected = Vec::new();
    let mut bytes = 0usize;
    for key in keys {
        if selected.len() == limit {
            return Ok((selected, true));
        }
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
            return Ok((selected, true));
        }
        selected.push(key.to_owned());
    }
    Ok((selected, false))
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
            || selection.map_or_else(
                || after.is_some_and(|after| key.as_str() <= after),
                |keys| keys.binary_search(&key).is_err(),
            )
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
