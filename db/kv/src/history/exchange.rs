use postcard::experimental::serialized_size;

use core::{
    fmt::Debug,
    future::ready,
    mem::take,
    pin::pin,
    task::{Context, Waker},
};
use std::collections::{BTreeMap, BTreeSet};

use btree::{BTree, BTreeResult, BTreeTransaction};
use kv_store::{
    ChangeApply, KvHistoryInventory, KvInvalidation, KvStore, KvTransaction, NativeChange,
    decode_document_id,
};

use value::Value;

use super::{
    Config, Error, KvChange, KvChanges, KvInventory, KvManifest, KvSnapshot, Message, SyncRole,
    SyncTransport, decode_frame, encode_frame, protocol::VERSION,
};

/// Validates the touched reconciled values against the live values before the batch.
/// A touched value of `None` represents deletion.
pub trait CandidateValidator<'a>:
    Fn(
        Vec<(String, Option<Value>)>,
        Vec<(String, Value)>,
    ) -> platform::BoxFuture<'a, Result<(), String>>
    + platform::MaybeSync
{
}

impl<'a, F> CandidateValidator<'a> for F where
    F: Fn(
            Vec<(String, Option<Value>)>,
            Vec<(String, Value)>,
        ) -> platform::BoxFuture<'a, Result<(), String>>
        + platform::MaybeSync
{
}

/// Synchronizes history without a pre-apply check.
///
/// # Errors
///
/// Returns an error for transport, protocol, or history failure.
pub async fn synchronize<B, T>(
    store: &KvStore<B>,
    transport: &mut T,
    role: SyncRole,
    config: Config,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
{
    synchronize_checked(store, transport, role, config, || ready(Ok(()))).await
}

/// Broad discovery, native incremental transfer, and merge-preserving snapshot recovery.
/// Checks run before complete atomic incoming batches. Discard transport after failure.
///
/// # Errors
///
/// Returns an error for transport, protocol, pre-apply, or history failure.
pub async fn synchronize_checked<B, T, Q, U>(
    store: &KvStore<B>,
    transport: &mut T,
    role: SyncRole,
    config: Config,
    check: Q,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
{
    synchronize_selected_checked(
        store,
        &[KvInvalidation::All],
        transport,
        role,
        config,
        check,
    )
    .await
}

/// Select work before opening read snapshots.
///
/// Both peers compare the union of their keys; either peer's All forces broad discovery.
/// Acknowledge selected work only after success. New peers, reconnects and unknown/gapped work
/// must select All. Local subscriptions cannot observe remote-only writes: callers must arrange a
/// remote wakeup/receive loop or explicitly reconcile, even when local work is empty.
///
/// # Errors
///
/// Returns an error for transport, protocol, pre-apply, or history failure.
pub async fn synchronize_selected_checked<B, T, Q, U>(
    store: &KvStore<B>,
    invalidations: &[KvInvalidation],
    transport: &mut T,
    role: SyncRole,
    config: Config,
    check: Q,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
{
    synchronize_selected_validated(
        store,
        invalidations,
        transport,
        role,
        config,
        check,
        (|| ready(Ok(())), None),
    )
    .await
}

/// Runs the selected checked exchange with optional candidate validation.
/// The apply guard is acquired before each incoming transaction and held through commit.
///
/// # Errors
///
/// Returns an error for transport, protocol, validation, pre-apply, or history failure.
#[allow(
    clippy::too_many_lines,
    reason = "one selected exchange owns setup, transfer, and completion"
)]
pub async fn synchronize_selected_validated<B, T, Q, U, L, V, G>(
    store: &KvStore<B>,
    invalidations: &[KvInvalidation],
    transport: &mut T,
    role: SyncRole,
    config: Config,
    mut check: Q,
    (mut lock_apply, validate): (L, Option<&dyn CandidateValidator<'_>>),
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    let mut session = SessionTransport {
        transport,
        received_bytes: 0,
    };
    let transport = &mut session;
    let local = if invalidations.contains(&KvInvalidation::All) {
        None
    } else {
        Some(
            invalidations
                .iter()
                .filter_map(|item| match item {
                    KvInvalidation::Generation { key, .. } => Some(key.clone()),
                    KvInvalidation::All => None,
                })
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>(),
        )
    };
    let remote;
    match role {
        SyncRole::Initiator => {
            send(transport, Message::Hello { version: VERSION }, config).await?;
            hello(&receive(transport, config).await?)?;
            send(transport, Message::Selection(local.clone()), config).await?;
            remote = selection(receive(transport, config).await?)?;
        }
        SyncRole::Responder => {
            hello(&receive(transport, config).await?)?;
            send(transport, Message::Hello { version: VERSION }, config).await?;
            remote = selection(receive(transport, config).await?)?;
            send(transport, Message::Selection(local.clone()), config).await?;
        }
    }
    let keys = match (local, remote) {
        (Some(a), Some(b)) => Some(
            a.into_iter()
                .chain(b)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>(),
        ),
        _ => None,
    };
    let local_inventory = inventory(store, keys.as_deref())
        .await
        .map_err(storage_error)?;
    let local_manifest = local_inventory
        .iter()
        .map(|item| KvManifest {
            id: item.id.clone(),
            head_digest: item.head_digest,
        })
        .collect::<Vec<_>>();
    let remote_manifest = match role {
        SyncRole::Initiator => {
            send_manifest(transport, &local_manifest, config).await?;
            receive_manifest(transport, config).await?
        }
        SyncRole::Responder => {
            let remote = receive_manifest(transport, config).await?;
            send_manifest(transport, &local_manifest, config).await?;
            remote
        }
    };
    let local_digests = local_manifest
        .iter()
        .map(|item| (item.id.as_slice(), item.head_digest))
        .collect::<BTreeMap<_, _>>();
    let remote_digests = remote_manifest
        .iter()
        .map(|item| (item.id.as_slice(), item.head_digest))
        .collect::<BTreeMap<_, _>>();
    let local_needed = local_inventory
        .iter()
        .filter(|item| remote_digests.get(item.id.as_slice()) != Some(&item.head_digest))
        .map(|item| KvInventory {
            id: item.id.clone(),
            hashes: item.hashes.clone(),
        })
        .collect::<Vec<_>>();
    let remote_needed_ids = remote_manifest
        .iter()
        .filter(|item| local_digests.get(item.id.as_slice()) != Some(&item.head_digest))
        .map(|item| item.id.as_slice())
        .collect::<BTreeSet<_>>();
    let remote_needed = match role {
        SyncRole::Initiator => {
            send_inventory(transport, &local_needed, config).await?;
            receive_inventory(transport, config).await?
        }
        SyncRole::Responder => {
            let remote = receive_inventory(transport, config).await?;
            send_inventory(transport, &local_needed, config).await?;
            remote
        }
    };
    if remote_needed
        .iter()
        .any(|item| !remote_needed_ids.contains(item.id.as_slice()))
        || remote_needed.len() != remote_needed_ids.len()
    {
        return Err(Error::InvalidFrame);
    }
    match role {
        SyncRole::Initiator => {
            send_direction(store, transport, &local_needed, &remote_needed, config).await?;
            receive_direction(
                store,
                transport,
                &remote_needed,
                config,
                &mut check,
                &mut lock_apply,
                validate,
            )
            .await?;
            send(transport, Message::Finished, config).await?;
            if receive(transport, config).await? != Message::Finished {
                return Err(Error::UnexpectedMessage);
            }
        }
        SyncRole::Responder => {
            receive_direction(
                store,
                transport,
                &remote_needed,
                config,
                &mut check,
                &mut lock_apply,
                validate,
            )
            .await?;
            send_direction(store, transport, &local_needed, &remote_needed, config).await?;
            if receive(transport, config).await? != Message::Finished {
                return Err(Error::UnexpectedMessage);
            }
            send(transport, Message::Finished, config).await?;
        }
    }
    Ok(())
}

fn selection<E>(message: Message) -> Result<Option<Vec<String>>, Error<E>> {
    if let Message::Selection(keys) = message {
        Ok(keys)
    } else {
        Err(Error::UnexpectedMessage)
    }
}
const fn hello<E>(message: &Message) -> Result<(), Error<E>> {
    match message {
        Message::Hello { version: VERSION } => Ok(()),
        Message::Hello { version } => Err(Error::UnsupportedVersion(*version)),
        _ => Err(Error::UnexpectedMessage),
    }
}

async fn inventory<B: BTree<Vec<u8>, Vec<u8>>>(
    store: &KvStore<B>,
    keys: Option<&[String]>,
) -> BTreeResult<Vec<KvHistoryInventory>> {
    if keys.is_some_and(<[String]>::is_empty) {
        return Ok(Vec::new());
    }
    let tx = store.transaction().await?;
    let histories = tx.inventories(keys).await?;
    tx.rollback().await?;
    Ok(histories)
}
async fn send_manifest<T: SyncTransport>(
    transport: &mut SessionTransport<'_, T>,
    items: &[KvManifest],
    config: Config,
) -> Result<(), Error<T::Error>> {
    let mut remaining = items;
    while !remaining.is_empty() {
        let count = batch_len(remaining, config)?;
        send(
            transport,
            Message::Manifest(remaining[..count].to_vec()),
            config,
        )
        .await?;
        remaining = &remaining[count..];
    }
    send(transport, Message::End, config).await
}
async fn receive_manifest<T: SyncTransport>(
    transport: &mut SessionTransport<'_, T>,
    config: Config,
) -> Result<Vec<KvManifest>, Error<T::Error>> {
    let mut items = Vec::new();
    let mut ids = BTreeSet::new();
    let mut bytes = 0usize;
    loop {
        let (message, frame_bytes) = transport.receive(config).await?;
        match message {
            Message::Manifest(batch) => {
                bytes = bytes.saturating_add(frame_bytes);
                if bytes > config.max_inventory_bytes
                    || items.len().saturating_add(batch.len()) > config.max_inventory_entries
                {
                    return Err(Error::FrameTooLarge);
                }
                for item in batch {
                    if !ids.insert(item.id.clone()) {
                        return Err(Error::InvalidFrame);
                    }
                    items.push(item);
                }
            }
            Message::End => return Ok(items),
            _ => return Err(Error::UnexpectedMessage),
        }
    }
}
async fn send_inventory<T: SyncTransport>(
    transport: &mut SessionTransport<'_, T>,
    items: &[KvInventory],
    config: Config,
) -> Result<(), Error<T::Error>> {
    let mut remaining = items;
    while !remaining.is_empty() {
        let first = &remaining[0];
        if !batch_fits(encoded_size(first)?, 1, config)? {
            let overhead = encoded_size(&KvInventory {
                id: first.id.clone(),
                hashes: Vec::new(),
            })?;
            let fixed = 1usize
                .saturating_add(encoded_size(&1)?)
                .saturating_add(overhead.saturating_sub(encoded_size(&0)?));
            let available = config.max_frame_bytes.saturating_sub(fixed);
            let mut count = available / 32;
            loop {
                let next = available.saturating_sub(encoded_size(&count)?) / 32;
                if next == count {
                    break;
                }
                count = next;
            }
            if count == 0 || first.hashes.is_empty() {
                return Err(Error::FrameTooLarge);
            }
            for hashes in first.hashes.chunks(count) {
                send(
                    transport,
                    Message::Inventory(vec![KvInventory {
                        id: first.id.clone(),
                        hashes: hashes.to_vec(),
                    }]),
                    config,
                )
                .await?;
            }
            remaining = &remaining[1..];
            continue;
        }
        let count = batch_len(remaining, config)?;
        send(
            transport,
            Message::Inventory(remaining[..count].to_vec()),
            config,
        )
        .await?;
        remaining = &remaining[count..];
    }
    send(transport, Message::End, config).await
}
fn encoded_size<E>(value: &impl serde::Serialize) -> Result<usize, Error<E>> {
    serialized_size(value).map_err(|error| Error::Codec(error.to_string()))
}

fn batch_fits<E>(bytes: usize, count: usize, config: Config) -> Result<bool, Error<E>> {
    Ok(count <= config.max_snapshots_per_batch
        && 1usize
            .saturating_add(encoded_size(&count)?)
            .saturating_add(bytes)
            <= config.max_frame_bytes)
}

fn batch_len<E>(items: &[impl serde::Serialize], config: Config) -> Result<usize, Error<E>> {
    let mut bytes = 0usize;
    let mut count = 0;
    for item in items.iter().take(config.max_snapshots_per_batch) {
        bytes = bytes.saturating_add(encoded_size(item)?);
        if !batch_fits(bytes, count + 1, config)? {
            break;
        }
        count += 1;
    }
    if count == 0 {
        return Err(Error::FrameTooLarge);
    }
    Ok(count)
}

async fn receive_inventory<T: SyncTransport>(
    transport: &mut SessionTransport<'_, T>,
    config: Config,
) -> Result<Vec<KvInventory>, Error<T::Error>> {
    let mut items: Vec<KvInventory> = Vec::new();
    let mut ids = BTreeSet::new();
    let mut bytes = 0usize;
    loop {
        let (message, frame_bytes) = transport.receive(config).await?;
        match message {
            Message::Inventory(batch) => {
                bytes = bytes.saturating_add(frame_bytes);
                if bytes > config.max_inventory_bytes {
                    return Err(Error::FrameTooLarge);
                }
                for item in batch {
                    if let Some(last) = items.last_mut().filter(|last| last.id == item.id) {
                        if item.hashes.is_empty() || last.hashes.is_empty() {
                            return Err(Error::InvalidFrame);
                        }
                        last.hashes.extend(item.hashes);
                    } else {
                        if items.len() == config.max_inventory_entries {
                            return Err(Error::FrameTooLarge);
                        }
                        if !ids.insert(item.id.clone()) {
                            return Err(Error::InvalidFrame);
                        }
                        items.push(item);
                    }
                }
            }
            Message::End => return Ok(items),
            _ => return Err(Error::UnexpectedMessage),
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one directional session owns inventory, deltas, snapshots, and completion"
)]
async fn send_direction<B: BTree<Vec<u8>, Vec<u8>>, T: SyncTransport>(
    store: &KvStore<B>,
    transport: &mut SessionTransport<'_, T>,
    local: &[KvInventory],
    remote: &[KvInventory],
    config: Config,
) -> Result<(), Error<T::Error>> {
    let remote = remote
        .iter()
        .map(|item| (item.id.as_slice(), item.hashes.as_slice()))
        .collect::<BTreeMap<_, _>>();
    let local = local
        .iter()
        .filter(|item| {
            !remote
                .get(item.id.as_slice())
                .is_some_and(|known| item.hashes.iter().all(|hash| known.contains(hash)))
        })
        .collect::<Vec<_>>();
    // Each complete batch is prepared in one transaction and released before network I/O.
    let mut remaining = local.as_slice();
    while !remaining.is_empty() {
        let tx = store.transaction().await.map_err(storage_error)?;
        let mut snapshots = Vec::new();
        let mut deltas = Vec::new();
        let mut delta_keys = Vec::new();
        let mut snapshot_bytes = 0;
        let mut delta_bytes = 0;
        let mut consumed = 0;
        for item in remaining.iter().take(config.max_snapshots_per_batch.max(1)) {
            let (key, _) = decode_document_id(&item.id).map_err(storage_error)?;
            if let Some(known) = remote.get(item.id.as_slice()) {
                let changes = tx
                    .export_changes(&item.id, known)
                    .await
                    .map_err(storage_error)?;
                if !changes.is_empty() {
                    let delta = KvChanges {
                        id: item.id.clone(),
                        changes: changes
                            .into_iter()
                            .map(|change| KvChange {
                                hash: change.hash,
                                deps: change.deps,
                                payload: change.payload,
                            })
                            .collect(),
                    };
                    let bytes = encoded_size(&delta)?;
                    if !batch_fits(delta_bytes + bytes, deltas.len() + 1, config)? {
                        if snapshots.is_empty() && deltas.is_empty() {
                            return Err(Error::FrameTooLarge);
                        }
                        break;
                    }
                    delta_bytes += bytes;
                    delta_keys.push(key);
                    deltas.push(delta);
                }
            } else if let Some((key, payload)) =
                tx.export_snapshot(&key).await.map_err(storage_error)?
            {
                let snapshot = KvSnapshot { key, payload };
                let bytes = encoded_size(&snapshot)?;
                if !batch_fits(snapshot_bytes + bytes, snapshots.len() + 1, config)? {
                    if snapshots.is_empty() && deltas.is_empty() {
                        return Err(Error::FrameTooLarge);
                    }
                    break;
                }
                snapshot_bytes += bytes;
                snapshots.push(snapshot);
            }
            consumed += 1;
        }
        tx.rollback().await.map_err(storage_error)?;
        remaining = &remaining[consumed..];
        if !snapshots.is_empty() {
            send(transport, Message::Snapshots(snapshots), config).await?;
            if receive(transport, config).await? != Message::Applied {
                return Err(Error::UnexpectedMessage);
            }
        }
        if !deltas.is_empty() {
            send(transport, Message::Changes(deltas), config).await?;
            match receive(transport, config).await? {
                Message::Applied => {}
                Message::Recover => {
                    let mut keys = delta_keys.as_slice();
                    while !keys.is_empty() {
                        let tx = store.transaction().await.map_err(storage_error)?;
                        let mut snapshots = Vec::new();
                        let mut bytes = 0;
                        let mut consumed = 0;
                        for key in keys {
                            if let Some((key, payload)) =
                                tx.export_snapshot(key).await.map_err(storage_error)?
                            {
                                let snapshot = KvSnapshot { key, payload };
                                let size = encoded_size(&snapshot)?;
                                if !batch_fits(bytes + size, snapshots.len() + 1, config)? {
                                    if snapshots.is_empty() {
                                        return Err(Error::FrameTooLarge);
                                    }
                                    break;
                                }
                                bytes += size;
                                snapshots.push(snapshot);
                            }
                            consumed += 1;
                        }
                        tx.rollback().await.map_err(storage_error)?;
                        keys = &keys[consumed..];
                        send(transport, Message::Snapshots(snapshots), config).await?;
                        if receive(transport, config).await? != Message::Applied {
                            return Err(Error::UnexpectedMessage);
                        }
                    }
                }
                _ => return Err(Error::UnexpectedMessage),
            }
        }
    }
    send(transport, Message::End, config).await
}

async fn receive_direction<B, T, Q, U, L, V, G>(
    store: &KvStore<B>,
    transport: &mut SessionTransport<'_, T>,
    advertised: &[KvInventory],
    config: Config,
    check: &mut Q,
    lock_apply: &mut L,
    validate: Option<&dyn CandidateValidator<'_>>,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    let advertised_keys = advertised
        .iter()
        .filter_map(|item| decode_document_id(&item.id).ok().map(|(key, _)| key))
        .collect::<BTreeSet<_>>();
    let mut recovery: Vec<KvChanges> = Vec::new();
    let mut snapshots = BTreeMap::new();
    let mut recovery_bytes = 0usize;
    loop {
        let (mut message, frame_bytes) = transport.receive(config).await?;
        if message == Message::End && recovery.is_empty() {
            return Ok(());
        }
        if !matches!(message, Message::Snapshots(_) | Message::Changes(_))
            || (!recovery.is_empty() && !matches!(message, Message::Snapshots(_)))
        {
            return Err(Error::UnexpectedMessage);
        }
        let ids: Vec<&[u8]> = match &message {
            Message::Snapshots(items) => items.iter().map(|item| item.key.id.as_slice()).collect(),
            Message::Changes(items) => items.iter().map(|item| item.id.as_slice()).collect(),
            _ => return Err(Error::UnexpectedMessage),
        };
        if ids.iter().any(|id| {
            decode_document_id(id).map_or(true, |(key, _)| !advertised_keys.contains(&key))
        }) {
            return Err(Error::InvalidFrame);
        }
        if !recovery.is_empty() {
            recovery_bytes = recovery_bytes.saturating_add(frame_bytes);
            if recovery_bytes > config.max_inventory_bytes {
                return Err(Error::FrameTooLarge);
            }
            let expected = recovery
                .iter()
                .map(|item| decode_document_id(&item.id).map(|(key, _)| key))
                .collect::<BTreeResult<BTreeSet<_>>>()
                .map_err(storage_error)?;
            let Message::Snapshots(items) = message else {
                unreachable!("only snapshots are accepted during recovery");
            };
            if items.is_empty() {
                return Err(storage_error(btree::BTreeError::InvalidDocument));
            }
            for item in items {
                let (key, _) = decode_document_id(&item.key.id).map_err(storage_error)?;
                if !expected.contains(&key) || snapshots.contains_key(&key) {
                    return Err(Error::InvalidFrame);
                }
                snapshots.insert(key, item);
            }
            if snapshots.len() < expected.len() {
                // Acknowledge staging, but commit only the complete original Changes batch.
                send(transport, Message::Applied, config).await?;
                continue;
            }
            message = Message::Snapshots(take(&mut snapshots).into_values().collect());
        }
        let applied = match async {
            let _guard = lock_apply().await.map_err(Error::Transport)?;
            apply_batch(store, &message, &recovery, check, validate).await
        }
        .await
        {
            Ok(applied) => applied,
            Err(error) => {
                let mut notification = pin!(send(transport, Message::Abort, config));
                let _ = notification
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()));
                return Err(error);
            }
        };
        if applied {
            recovery.clear();
            recovery_bytes = 0;
        } else if let Message::Changes(items) = message {
            recovery_bytes = frame_bytes;
            recovery = items;
        }
        send(
            transport,
            if applied {
                Message::Applied
            } else {
                Message::Recover
            },
            config,
        )
        .await?;
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one batch apply owns validation, recovery, and commit"
)]
async fn apply_batch<B: BTree<Vec<u8>, Vec<u8>>, Q, U, E>(
    store: &KvStore<B>,
    message: &Message,
    recovery: &[KvChanges],
    check: &mut Q,
    validate: Option<&dyn CandidateValidator<'_>>,
) -> Result<bool, Error<E>>
where
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
{
    let mut tx = store.transaction().await.map_err(storage_error)?;
    let previous = if validate.is_some() {
        let ids: Vec<&[u8]> = match message {
            Message::Snapshots(items) => items.iter().map(|item| item.key.id.as_slice()).collect(),
            Message::Changes(items) => items.iter().map(|item| item.id.as_slice()).collect(),
            _ => return Ok(false),
        };
        let keys = ids
            .into_iter()
            .map(|id| decode_document_id(id).map(|(key, _)| key))
            .collect::<BTreeResult<BTreeSet<_>>>()
            .map_err(storage_error)?;
        let mut values = Vec::new();
        for key in keys {
            match tx.candidate(&key).await {
                Ok(Some(value)) => values.push((key, value)),
                Ok(None) => {}
                Err(error) => {
                    tx.rollback().await.map_err(storage_error)?;
                    return Err(storage_error(error));
                }
            }
        }
        values
    } else {
        Vec::new()
    };
    let result: BTreeResult<bool> = async {
        match message {
            Message::Snapshots(items) => {
                for item in items {
                    tx.import_snapshot((item.key.clone(), item.payload.clone()))
                        .await?;
                }
            }
            Message::Changes(items) => {
                for item in items {
                    let changes = item
                        .changes
                        .iter()
                        .map(|change| NativeChange {
                            hash: change.hash,
                            deps: change.deps.clone(),
                            payload: change.payload.clone(),
                        })
                        .collect::<Vec<_>>();
                    if tx.import_changes(&item.id, &changes).await?
                        == ChangeApply::MissingDependencies
                    {
                        return Ok(false);
                    }
                }
            }
            _ => unreachable!("only complete data batches reach apply"),
        }
        for required in recovery {
            let (key, generation) = decode_document_id(&required.id)?;
            if !tx
                .contains_changes(
                    &key,
                    generation,
                    &required
                        .changes
                        .iter()
                        .map(|change| change.hash)
                        .collect::<Vec<_>>(),
                )
                .await?
            {
                return Err(btree::BTreeError::InvalidDocument);
            }
        }
        Ok(true)
    }
    .await;
    match result {
        Ok(true) => {
            if let Some(validate) = validate
                && let Err(error) = validate_candidates(&tx, message, previous, validate).await
            {
                tx.rollback().await.map_err(storage_error)?;
                return Err(error);
            }
            if let Err(reason) = check().await {
                tx.rollback().await.map_err(storage_error)?;
                return Err(Error::PreApply(reason));
            }
            tx.commit().await.map_err(storage_error)?;
            Ok(true)
        }
        Ok(false) => {
            tx.rollback().await.map_err(storage_error)?;
            Ok(false)
        }
        Err(error) => {
            let _ = tx.rollback().await;
            Err(storage_error(error))
        }
    }
}
async fn validate_candidates<T: BTreeTransaction<Vec<u8>, Vec<u8>>, E>(
    tx: &KvTransaction<T>,
    message: &Message,
    previous: Vec<(String, Value)>,
    validate: &dyn CandidateValidator<'_>,
) -> Result<(), Error<E>> {
    let ids = match message {
        Message::Snapshots(items) => items
            .iter()
            .map(|item| item.key.id.as_slice())
            .collect::<BTreeSet<_>>(),
        Message::Changes(items) => items
            .iter()
            .map(|item| item.id.as_slice())
            .collect::<BTreeSet<_>>(),
        _ => unreachable!("only data batches reach validation"),
    };
    let mut candidates = Vec::with_capacity(ids.len());
    for id in ids {
        let (key, _) = decode_document_id(id).map_err(storage_error)?;
        let value = tx.candidate(&key).await.map_err(storage_error)?;
        candidates.push((key, value));
    }
    validate(candidates, previous).await.map_err(Error::Storage)
}

async fn send<T: SyncTransport>(
    transport: &mut SessionTransport<'_, T>,
    message: Message,
    config: Config,
) -> Result<(), Error<T::Error>> {
    let frame = encode_frame(&message, config).map_err(|error| match error {
        Error::FrameTooLarge => Error::FrameTooLarge,
        _ => Error::InvalidFrame,
    })?;
    transport
        .transport
        .send(frame)
        .await
        .map_err(Error::Transport)
}
async fn receive<T: SyncTransport>(
    transport: &mut SessionTransport<'_, T>,
    config: Config,
) -> Result<Message, Error<T::Error>> {
    Ok(transport.receive(config).await?.0)
}

struct SessionTransport<'a, T> {
    transport: &'a mut T,
    received_bytes: usize,
}

impl<T: SyncTransport> SessionTransport<'_, T> {
    async fn receive(&mut self, config: Config) -> Result<(Message, usize), Error<T::Error>> {
        let frame = self.transport.receive().await.map_err(Error::Transport)?;
        if frame.len() > config.max_frame_bytes {
            return Err(Error::FrameTooLarge);
        }
        self.charge(frame.len(), config.max_session_bytes)?;
        let message = decode_frame(&frame, config)?;
        self.charge(decoded_bytes(&message), config.max_session_bytes)?;
        self.transport
            .validate_message(&message)
            .map_err(Error::Transport)?;
        Ok((message, frame.len()))
    }

    const fn charge(&mut self, bytes: usize, max: usize) -> Result<(), Error<T::Error>> {
        let size = self.received_bytes.saturating_add(bytes);
        if size > max {
            return Err(Error::SessionTooLarge { size, max });
        }
        self.received_bytes = size;
        Ok(())
    }
}

fn decoded_bytes(message: &Message) -> usize {
    fn allocated<T>(items: &Vec<T>, nested: impl Fn(&T) -> usize) -> usize {
        items.iter().fold(
            items.capacity().saturating_mul(size_of::<T>()),
            |bytes, item| bytes.saturating_add(nested(item)),
        )
    }

    match message {
        Message::Selection(Some(keys)) => allocated(keys, String::capacity),
        Message::Manifest(items) => allocated(items, |item| item.id.capacity()),
        Message::Inventory(items) => allocated(items, |item| {
            item.id
                .capacity()
                .saturating_add(allocated(&item.hashes, |_| 0))
        }),
        Message::Snapshots(items) => allocated(items, |item| {
            item.key
                .id
                .capacity()
                .saturating_add(item.payload.capacity())
        }),
        Message::Changes(items) => allocated(items, |item| {
            item.id
                .capacity()
                .saturating_add(allocated(&item.changes, |change| {
                    change
                        .payload
                        .capacity()
                        .saturating_add(allocated(&change.deps, |_| 0))
                }))
        }),
        _ => 0,
    }
}
fn storage_error<E: Debug, T>(error: E) -> Error<T> {
    Error::Storage(format!("{error:?}"))
}
