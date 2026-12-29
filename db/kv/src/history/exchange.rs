use core::future::ready;
use std::collections::BTreeSet;

use btree::BTree;
use kv_store::{KvInvalidation, KvStore};

use value::Value;

use super::{
    Config, Error, Message, SyncRole, SyncTransport,
    discovery::{Discovery, exchange_pair},
    frames::{Exchange, rejection},
    resume::Progress,
    transfer::{Apply, transfer_range},
};

/// Local records stored atomically with the incoming KV batch.
pub trait LocalBindings: platform::MaybeSend {
    /// Records an immutable binding, or returns false for a different value.
    fn bind<'a>(
        &'a mut self,
        key: &'a [u8],
        value: &'a [u8],
    ) -> platform::BoxFuture<'a, btree::BTreeResult<bool>>;
}

/// Validates reconciled values before the batch commits. A value of `None` represents deletion.
pub trait CandidateValidator: platform::MaybeSync {
    fn validate<'a>(
        &'a self,
        candidates: Vec<(String, Option<Value>)>,
        bindings: &'a mut dyn LocalBindings,
    ) -> platform::BoxFuture<'a, Result<(), String>>;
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
    (mut lock_apply, validate): (L, Option<&dyn CandidateValidator>),
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    let mut exchange = Exchange {
        transport,
        config: config.shared(config),
    };
    let result = run(
        store,
        invalidations,
        role,
        &mut exchange,
        Apply {
            check: &mut check,
            lock: &mut lock_apply,
            validate,
        },
    )
    .await;
    if let Some(reason) = result.as_ref().err().and_then(rejection) {
        let _ = exchange.send_control(&Message::Abort(reason)).await;
    }
    result
}

async fn run<B, T, Q, U, L, V, G>(
    store: &KvStore<B>,
    invalidations: &[KvInvalidation],
    role: SyncRole,
    exchange: &mut Exchange<'_, T>,
    mut apply: Apply<'_, Q, L>,
) -> Result<(), Error<T::Error>>
where
    B: BTree<Vec<u8>, Vec<u8>>,
    T: SyncTransport,
    Q: FnMut() -> U,
    U: Future<Output = Result<(), String>>,
    L: FnMut() -> V,
    V: Future<Output = Result<G, T::Error>>,
{
    // The fixed bootstrap limit admits the compact offer on both peers before negotiation.
    const BOOTSTRAP_BYTES: usize = 32;
    let limits = exchange.config;
    if limits.max_frame_bytes < BOOTSTRAP_BYTES {
        return Err(Error::FrameTooLarge);
    }
    exchange.config.max_frame_bytes = BOOTSTRAP_BYTES;
    let all = invalidations.contains(&KvInvalidation::All);
    let selection = Message::Selection { all, limits };
    let Message::Selection {
        all: remote_all,
        limits: remote_limits,
    } = exchange_pair(exchange, role, &selection).await?
    else {
        return Err(Error::UnexpectedMessage);
    };
    exchange.config = limits.shared(remote_limits);
    if exchange.config.max_frame_bytes < BOOTSTRAP_BYTES {
        return Err(Error::FrameTooLarge);
    }
    if exchange.config.max_inventory_entries == 0 || exchange.config.max_snapshots_per_batch == 0 {
        return Err(Error::Capacity {
            item: "page entries",
            max: 0,
        });
    }
    let selected = if all || remote_all {
        None
    } else {
        Some(
            invalidations
                .iter()
                .filter_map(|entry| match entry {
                    KvInvalidation::Generation { key, .. } => Some(key.as_str()),
                    KvInvalidation::All => None,
                })
                .collect::<BTreeSet<_>>(),
        )
    };
    let mut progress = Progress::begin(store, exchange, role, selected.is_none()).await?;
    let mut discovery = Discovery::new(selected);
    discovery.after = progress.after().map(str::to_owned);
    while let Some(range) = discovery.next(store, exchange, role).await? {
        transfer_range(store, exchange, role, range, &mut apply).await?;
        progress
            .finish_range(store, exchange, role, discovery.after.as_deref())
            .await?;
    }
    if exchange_pair(exchange, role, &Message::Finished).await? != Message::Finished {
        return Err(Error::UnexpectedMessage);
    }
    Progress::finish(exchange);
    Ok(())
}
