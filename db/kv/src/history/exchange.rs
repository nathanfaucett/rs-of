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
    ChangeApply, KvInvalidation, KvStore, KvTransaction, NativeChange, decode_document_id,
};

use value::Value;

use super::{
    Config, Error, KvChange, KvChanges, KvInventory, KvSnapshot, Message, SyncRole, SyncTransport,
    decode_frame, encode_frame, protocol::VERSION,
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
    match role {
        SyncRole::Initiator => {
            send_direction(store, transport, keys.as_deref(), config).await?;
            receive_direction(
                store,
                transport,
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
                config,
                &mut check,
                &mut lock_apply,
                validate,
            )
            .await?;
            send_direction(store, transport, keys.as_deref(), config).await?;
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
) -> BTreeResult<Vec<KvInventory>> {
    let tx = store.transaction().await?;
    let histories = if let Some(keys) = keys {
        let mut histories = Vec::new();
        for key in keys {
            if let Some(history) = tx.history(key).await? {
                histories.push(history);
            }
        }
        histories
    } else {
        tx.histories().await?
    };
    tx.rollback().await?;
    Ok(histories
        .into_iter()
        .map(|history| KvInventory {
            id: history.id,
            hashes: history
                .changes
                .into_iter()
                .map(|change| change.hash)
                .collect(),
        })
        .collect())
}
async fn send_inventory<T: SyncTransport>(
    transport: &mut T,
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
            let mut count = config.max_frame_bytes.saturating_sub(overhead) / 32;
            while count > 0
                && !batch_fits(overhead - 1 + encoded_size(&count)? + count * 32, 1, config)?
            {
                count -= 1;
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
    transport: &mut T,
    config: Config,
) -> Result<Vec<KvInventory>, Error<T::Error>> {
    let mut items: Vec<KvInventory> = Vec::new();
    let mut ids = BTreeSet::new();
    let mut bytes = 0usize;
    loop {
        let frame = transport.receive().await.map_err(Error::Transport)?;
        match decode_frame(&frame, config)? {
            Message::Inventory(batch) => {
                bytes = bytes.saturating_add(frame.len());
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
    transport: &mut T,
    keys: Option<&[String]>,
    config: Config,
) -> Result<(), Error<T::Error>> {
    let mut local = inventory(store, keys).await.map_err(storage_error)?;
    send_inventory(transport, &local, config).await?;
    let remote = receive_inventory(transport, config)
        .await?
        .into_iter()
        .map(|item| (item.id, item.hashes))
        .collect::<BTreeMap<_, _>>();
    local.retain(|item| {
        !remote.get(&item.id).is_some_and(|known| {
            let known = known.iter().collect::<BTreeSet<_>>();
            item.hashes.iter().all(|hash| known.contains(hash))
        })
    });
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
            let Some(current) = tx.history(&key).await.map_err(storage_error)? else {
                consumed += 1;
                continue;
            };
            if let Some(known) = remote.get(&current.id) {
                let changes = tx
                    .export_changes(&current.id, known)
                    .await
                    .map_err(storage_error)?;
                if !changes.is_empty() {
                    let delta = KvChanges {
                        id: current.id,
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
    transport: &mut T,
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
    let advertised = receive_inventory(transport, config).await?;
    let keys = advertised
        .iter()
        .map(|item| decode_document_id(&item.id).map(|(key, _)| key))
        .collect::<BTreeResult<Vec<_>>>()
        .map_err(storage_error)?;
    send_inventory(
        transport,
        &inventory(store, Some(&keys)).await.map_err(storage_error)?,
        config,
    )
    .await?;
    let mut recovery: Vec<KvChanges> = Vec::new();
    let mut snapshots = BTreeMap::new();
    let mut recovery_bytes = 0usize;
    loop {
        let frame = transport.receive().await.map_err(Error::Transport)?;
        let mut message = decode_frame(&frame, config)?;
        if message == Message::End && recovery.is_empty() {
            return Ok(());
        }
        if !matches!(message, Message::Snapshots(_) | Message::Changes(_))
            || (!recovery.is_empty() && !matches!(message, Message::Snapshots(_)))
        {
            return Err(Error::UnexpectedMessage);
        }
        if !recovery.is_empty() {
            recovery_bytes = recovery_bytes.saturating_add(frame.len());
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
        match tx.scan_all(i64::MIN).await {
            Ok(values) => values,
            Err(error) => {
                tx.rollback().await.map_err(storage_error)?;
                return Err(storage_error(error));
            }
        }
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
            let current = tx
                .history(&key)
                .await?
                .ok_or(btree::BTreeError::InvalidDocument)?;
            let (_, current_generation) = decode_document_id(&current.id)?;
            if current_generation < generation
                || (current_generation == generation
                    && required.changes.iter().any(|change| {
                        !current
                            .changes
                            .iter()
                            .any(|known| known.hash == change.hash)
                    }))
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
        Message::Snapshots(items) => items.iter().map(|item| &item.key.id).collect::<Vec<_>>(),
        Message::Changes(items) => items.iter().map(|item| &item.id).collect(),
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
    transport: &mut T,
    message: Message,
    config: Config,
) -> Result<(), Error<T::Error>> {
    let frame = encode_frame(&message, config).map_err(|error| match error {
        Error::FrameTooLarge => Error::FrameTooLarge,
        _ => Error::InvalidFrame,
    })?;
    transport.send(frame).await.map_err(Error::Transport)
}
async fn receive<T: SyncTransport>(
    transport: &mut T,
    config: Config,
) -> Result<Message, Error<T::Error>> {
    decode_frame(
        &transport.receive().await.map_err(Error::Transport)?,
        config,
    )
}
fn storage_error<E: Debug, T>(error: E) -> Error<T> {
    Error::Storage(format!("{error:?}"))
}
