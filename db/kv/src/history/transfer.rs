use core::mem::take;
use std::collections::{BTreeMap, BTreeSet};

use automerge::AutoCommit;
use btree::{BTree, BTreeError, BTreeTransaction};
use kv_store::{
    ChangeApply, HistoryExport, KvStore, KvTransaction, MAX_HISTORY_CHANGES, MAX_HISTORY_OPS,
    MAX_KEY_BYTES, NativeChange, decode_document_id,
};
use value::Value;

use super::{
    CandidateValidator, Error, KvChange, KvChanges, KvHeads, KvSnapshot, Message, SyncRole,
    SyncTransport,
    discovery::{KeyRange, exchange_pair},
    frames::{Exchange, allocated, charge, decoded_bytes, measure},
    raw_history,
};

pub struct Apply<'a, 'v, Q, L> {
    pub check: &'a mut Q,
    pub lock: &'a mut L,
    pub validate: Option<&'a dyn CandidateValidator<'v>>,
}

type Frontiers = BTreeMap<String, KvHeads>;

pub async fn transfer_range<B, T, Q, U, L, V, G>(
    store: &KvStore<B>,
    exchange: &mut Exchange<'_, T>,
    role: SyncRole,
    range: KeyRange,
    apply: &mut Apply<'_, '_, Q, L>,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    let heads = compare_heads(store, exchange, role, &range).await?;
    match role {
        SyncRole::Initiator => {
            send_direction(store, exchange, &range, &heads).await?;
            receive_direction(store, exchange, &range, apply).await
        }
        SyncRole::Responder => {
            receive_direction(store, exchange, &range, apply).await?;
            send_direction(store, exchange, &range, &heads).await
        }
    }
}

async fn compare_heads<B: BTree<Vec<u8>, Vec<u8>>, T: SyncTransport>(
    store: &KvStore<B>,
    exchange: &mut Exchange<'_, T>,
    role: SyncRole,
    range: &KeyRange,
) -> Result<Frontiers, Error<T::Error>> {
    let limit = exchange
        .config
        .max_inventory_bytes
        .min(exchange.config.max_session_bytes / 4);
    let mut local = Vec::new();
    let mut bytes = 0usize;
    for (key, item) in &range.local {
        if !range
            .remote
            .get(key)
            .is_some_and(|peer| peer.id == item.id && peer != item)
        {
            continue;
        }
        let page = store.read_snapshot().await.map_err(storage_error)?;
        let Some((id, heads)) = page.heads(key).await.map_err(storage_error)? else {
            continue;
        };
        bytes += size_of::<KvHeads>() + id.len() + heads.len() * 32;
        if bytes > limit {
            // The sender can still send a snapshot for a frontier that did not fit.
            break;
        }
        local.push(KvHeads { id, heads });
    }
    if range.local.iter().all(|(key, item)| {
        !range
            .remote
            .get(key)
            .is_some_and(|peer| peer.id == item.id && peer != item)
    }) {
        return Ok(Frontiers::new());
    }
    let Message::Heads(remote) = exchange_pair(exchange, role, &Message::Heads(local)).await?
    else {
        return Err(Error::UnexpectedMessage);
    };
    if remote.len() > range.remote.len()
        || allocated(&remote, |item| {
            item.id.capacity() + item.heads.capacity() * 32
        }) > limit
    {
        return Err(Error::Capacity {
            item: "range heads",
            max: limit,
        });
    }
    let mut result = Frontiers::new();
    for item in remote {
        let (key, generation) = protocol_id(&item.id)?;
        let Some(peer) = range.remote.get(&key) else {
            return Err(Error::InvalidFrame);
        };
        let advertised = protocol_id(&peer.id)?.1;
        if generation < advertised
            || !item.heads.windows(2).all(|pair| pair[0] < pair[1])
            || result.insert(key, item).is_some()
        {
            return Err(Error::InvalidFrame);
        }
    }
    Ok(result)
}

async fn send_direction<B: BTree<Vec<u8>, Vec<u8>>, T: SyncTransport>(
    store: &KvStore<B>,
    exchange: &mut Exchange<'_, T>,
    range: &KeyRange,
    frontiers: &Frontiers,
) -> Result<(), Error<T::Error>> {
    let max_batch = exchange.config.max_snapshots_per_batch;
    let target_bytes = exchange
        .config
        .max_frame_bytes
        .min(exchange.config.max_session_bytes / 8);
    let mut snapshots = Vec::new();
    let mut snapshot_bytes = 0usize;
    let mut deltas = Vec::new();
    let mut delta_bytes = 0usize;
    for (key, item) in &range.local {
        let remote = range.remote.get(key);
        if remote == Some(item) {
            continue;
        }
        let known = frontiers.get(key);
        let remote = match (known, remote) {
            (Some(frontier), _) => Some((frontier.id.as_slice(), frontier.heads.as_slice())),
            (None, Some(peer)) => Some((peer.id.as_slice(), &[][..])),
            (None, None) => None,
        };
        let page = store.read_snapshot().await.map_err(storage_error)?;
        let exported = page
            .export_history(key, remote)
            .await
            .map_err(storage_error)?;
        drop(page);
        match exported {
            HistoryExport::Unchanged => {}
            HistoryExport::Changes { id, changes } => {
                let delta = KvChanges {
                    id,
                    changes: changes
                        .into_iter()
                        .map(|change| KvChange {
                            hash: change.hash,
                            deps: change.deps,
                            payload: change.payload,
                        })
                        .collect(),
                };
                let size = measure(&delta)?;
                if !deltas.is_empty()
                    && (deltas.len() == max_batch || delta_bytes + size > target_bytes)
                {
                    send_deltas(store, exchange, take(&mut deltas)).await?;
                    delta_bytes = 0;
                }
                delta_bytes += size;
                deltas.push(delta);
            }
            HistoryExport::Snapshot { key, payload } => {
                let snapshot = KvSnapshot { key, payload };
                let size = measure(&snapshot)?;
                if !snapshots.is_empty()
                    && (snapshots.len() == max_batch || snapshot_bytes + size > target_bytes)
                {
                    send_batch(exchange, Message::Snapshots(take(&mut snapshots))).await?;
                    snapshot_bytes = 0;
                }
                snapshot_bytes += size;
                snapshots.push(snapshot);
            }
        }
    }
    if !snapshots.is_empty() {
        send_batch(exchange, Message::Snapshots(snapshots)).await?;
    }
    if !deltas.is_empty() {
        send_deltas(store, exchange, deltas).await?;
    }
    exchange.send_control(&Message::End).await
}

async fn send_deltas<B: BTree<Vec<u8>, Vec<u8>>, T: SyncTransport>(
    store: &KvStore<B>,
    exchange: &mut Exchange<'_, T>,
    changes: Vec<KvChanges>,
) -> Result<(), Error<T::Error>> {
    let keys = changes
        .iter()
        .map(|delta| protocol_id(&delta.id).map(|(key, _)| key))
        .collect::<Result<Vec<_>, _>>()?;
    exchange.send(&Message::Changes(changes)).await?;
    match exchange.receive().await? {
        Message::Applied => Ok(()),
        Message::Recover => {
            let mut snapshots = Vec::new();
            let mut bytes = 0usize;
            let page = store.read_snapshot().await.map_err(storage_error)?;
            for key in keys {
                let HistoryExport::Snapshot { key, payload } = page
                    .export_history(&key, None)
                    .await
                    .map_err(storage_error)?
                else {
                    return Err(Error::Validation("recovery snapshot is missing".into()));
                };
                let snapshot = KvSnapshot { key, payload };
                bytes += measure(&snapshot)?;
                exchange.charge(bytes.saturating_mul(2))?;
                snapshots.push(snapshot);
            }
            drop(page);
            send_batch(exchange, Message::Snapshots(snapshots)).await
        }
        _ => Err(Error::UnexpectedMessage),
    }
}

async fn send_batch<T: SyncTransport>(
    exchange: &mut Exchange<'_, T>,
    batch: Message,
) -> Result<(), Error<T::Error>> {
    exchange.send(&batch).await?;
    match exchange.receive().await? {
        Message::Applied => Ok(()),
        _ => Err(Error::UnexpectedMessage),
    }
}

async fn receive_direction<B, T, Q, U, L, V, G>(
    store: &KvStore<B>,
    exchange: &mut Exchange<'_, T>,
    range: &KeyRange,
    apply: &mut Apply<'_, '_, Q, L>,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    let mut seen = BTreeSet::new();
    loop {
        let message = exchange.receive().await?;
        if message == Message::End {
            return Ok(());
        }
        let keys = batch_keys(&message, range, exchange.config.max_snapshots_per_batch)?;
        if keys.iter().any(|key| !seen.insert(key.clone())) {
            return Err(Error::InvalidFrame);
        }
        if !validate_apply(store, exchange, message, &keys, apply).await? {
            return Err(Error::Validation(
                "snapshot is missing required changes".into(),
            ));
        }
        exchange.send_control(&Message::Applied).await?;
    }
}

fn batch_keys<E>(
    message: &Message,
    range: &KeyRange,
    max: usize,
) -> Result<BTreeSet<String>, Error<E>> {
    let ids = match message {
        Message::Snapshots(items) if !items.is_empty() && items.len() <= max => {
            for item in items {
                raw_history::validate(&item.payload, false)?;
            }
            items
                .iter()
                .map(|item| item.key.id.as_slice())
                .collect::<Vec<_>>()
        }
        Message::Changes(items) if !items.is_empty() && items.len() <= max => {
            for item in items {
                if item.changes.is_empty() {
                    return Err(Error::InvalidFrame);
                }
                if item.changes.len() > MAX_HISTORY_CHANGES {
                    return Err(Error::Capacity {
                        item: "Generation changes",
                        max: MAX_HISTORY_CHANGES,
                    });
                }
                let mut operations = 0;
                for change in &item.changes {
                    operations += raw_history::validate(&change.payload, true)?;
                    if operations > MAX_HISTORY_OPS {
                        return Err(Error::Capacity {
                            item: "Generation operations",
                            max: MAX_HISTORY_OPS,
                        });
                    }
                }
            }
            items.iter().map(|item| item.id.as_slice()).collect()
        }
        _ => return Err(Error::UnexpectedMessage),
    };
    let mut keys = BTreeSet::new();
    for id in ids {
        let (key, generation) = protocol_id(id)?;
        let Some(advertised) = range.remote.get(&key) else {
            return Err(Error::InvalidFrame);
        };
        if generation < protocol_id(&advertised.id)?.1 || !keys.insert(key) {
            return Err(Error::InvalidFrame);
        }
    }
    Ok(keys)
}

type Required = BTreeMap<String, (uuid::Uuid, Vec<[u8; 32]>)>;

#[allow(
    clippy::too_many_arguments,
    reason = "the staged batch and authorization share one transaction"
)]
async fn validate_apply<B, T, Q, U, L, V, G>(
    store: &KvStore<B>,
    exchange: &mut Exchange<'_, T>,
    mut message: Message,
    keys: &BTreeSet<String>,
    apply: &mut Apply<'_, '_, Q, L>,
) -> Result<bool, Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    let mut required = Required::new();
    loop {
        exchange
            .transport
            .validate_batch(&message)
            .map_err(Error::BatchRejected)?;
        {
            let _guard = (apply.lock)().await.map_err(Error::Transport)?;
            let mut tx = store.transaction().await.map_err(storage_error)?;
            let result = apply_batch(
                &mut tx,
                exchange.config.max_session_bytes,
                &message,
                keys,
                &required,
                apply.validate,
            )
            .await;
            match result {
                Ok(true) => {
                    if let Err(reason) = (apply.check)().await {
                        tx.rollback().await.map_err(storage_error)?;
                        return Err(Error::PreApply(reason));
                    }
                    tx.commit().await.map_err(storage_error)?;
                    return Ok(true);
                }
                Ok(false) => tx.rollback().await.map_err(storage_error)?,
                Err(error) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
            }
        }
        let Message::Changes(deltas) = message else {
            return Ok(false);
        };
        for delta in deltas {
            let (key, generation) = protocol_id(&delta.id)?;
            required.insert(
                key,
                (
                    generation,
                    delta
                        .changes
                        .into_iter()
                        .map(|change| change.hash)
                        .collect(),
                ),
            );
        }
        exchange.send_control(&Message::Recover).await?;
        message = exchange.receive().await?;
        let Message::Snapshots(snapshots) = &message else {
            return Err(Error::UnexpectedMessage);
        };
        if snapshots.len() != required.len() {
            return Err(Error::InvalidFrame);
        }
        let mut recovered = BTreeSet::new();
        for snapshot in snapshots {
            let (key, generation) = protocol_id(&snapshot.key.id)?;
            raw_history::validate(&snapshot.payload, false)?;
            if required
                .get(&key)
                .is_none_or(|(expected, _)| generation < *expected)
                || !recovered.insert(key)
            {
                return Err(Error::InvalidFrame);
            }
        }
    }
}

async fn apply_batch<T, E>(
    tx: &mut KvTransaction<T>,
    max_bytes: usize,
    message: &Message,
    keys: &BTreeSet<String>,
    required: &Required,
    validate: Option<&dyn CandidateValidator<'_>>,
) -> Result<bool, Error<E>>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>>,
{
    let mut value_bytes = decoded_bytes(message);
    for (key, (_, hashes)) in required {
        value_bytes += key.capacity() + hashes.capacity() * size_of::<[u8; 32]>();
    }
    charge(max_bytes, value_bytes)?;
    let mut previous = Vec::new();
    if validate.is_some() {
        for key in keys {
            if let Some(value) = tx.candidate(key).await.map_err(storage_error)? {
                value_bytes += measure(&value)? + key.len() + size_of::<(String, Value)>();
                charge(max_bytes, value_bytes)?;
                previous.push((key.clone(), value));
            }
        }
    }
    let imported: Result<bool, Error<E>> = async {
        match message {
            Message::Snapshots(items) => {
                for item in items {
                    charge(max_bytes, value_bytes.saturating_add(item.payload.len()))?;
                    let document = AutoCommit::load(&item.payload)
                        .map_err(|error| Error::Validation(error.to_string()))?;
                    tx.import_snapshot_document(&item.key, document)
                        .await
                        .map_err(import_error)?;
                }
            }
            Message::Changes(items) => {
                for item in items {
                    charge(max_bytes, value_bytes.saturating_add(measure(item)?))?;
                    let changes = item
                        .changes
                        .iter()
                        .map(|change| NativeChange {
                            hash: change.hash,
                            deps: change.deps.clone(),
                            payload: change.payload.clone(),
                        })
                        .collect::<Vec<_>>();
                    if tx
                        .import_changes(&item.id, &changes)
                        .await
                        .map_err(import_error)?
                        == ChangeApply::MissingDependencies
                    {
                        return Ok(false);
                    }
                }
            }
            _ => unreachable!("only complete data batches reach apply"),
        }
        for (key, (generation, hashes)) in required {
            if !tx
                .contains_changes(key, *generation, hashes)
                .await
                .map_err(storage_error)?
            {
                return Err(Error::Validation(
                    "recovery snapshot is missing required changes".into(),
                ));
            }
        }
        Ok(true)
    }
    .await;
    if !imported? {
        return Ok(false);
    }
    if let Some(validate) = validate {
        let mut candidates = Vec::new();
        for key in keys {
            let value = tx.candidate(key).await.map_err(storage_error)?;
            value_bytes += measure(&value)? + key.len() + size_of::<(String, Option<Value>)>();
            charge(max_bytes, value_bytes)?;
            candidates.push((key.clone(), value));
        }
        validate(candidates, previous)
            .await
            .map_err(Error::Validation)?;
    }
    Ok(true)
}

fn protocol_id<E>(id: &[u8]) -> Result<(String, uuid::Uuid), Error<E>> {
    if id.len() > MAX_KEY_BYTES * 2 + 18 {
        return Err(Error::Capacity {
            item: "key bytes",
            max: MAX_KEY_BYTES,
        });
    }
    let (key, generation) = decode_document_id(id).map_err(|_error| Error::InvalidFrame)?;
    if key.len() > MAX_KEY_BYTES {
        return Err(Error::Capacity {
            item: "key bytes",
            max: MAX_KEY_BYTES,
        });
    }
    Ok((key, generation))
}

pub fn storage_error<T>(error: BTreeError) -> Error<T> {
    match error {
        BTreeError::Capacity { item, max } => Error::Capacity { item, max },
        BTreeError::Conflict => Error::Interrupted,
        other => Error::Storage(other.to_string()),
    }
}

fn import_error<T>(error: BTreeError) -> Error<T> {
    match error {
        BTreeError::InvalidDocument | BTreeError::TypeMismatch => {
            Error::Validation(error.to_string())
        }
        other => storage_error(other),
    }
}
