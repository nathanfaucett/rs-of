//! SQL queries and transactions use `Client`. Storage lifecycle, hosting, and history use
//! `Database`. The operations below require the corresponding backend and features.
//!
//! # Queries
//!
//! - Obtain an embedded handle with `Database::client`. For gRPC, use `Client::connect`,
//!   `connect_with_ca`, `connect_with_identity`, or `connect_unix`. For PostgreSQL, use
//!   `Client::connect_postgres`. Set a request deadline with `Client::with_deadline`.
//! - Read the schema with `Client::schema` and run typed statements with `Client::execute`.
//!   Use `translate_and_execute`, `translate_and_execute_with_params`, or
//!   `translate_and_select` with a translator. With `sql`, use `execute_sql` for SQL text
//!   or `migrate` for explicit application migrations. `PostgresStatement::translate`
//!   translates a typed statement to PostgreSQL SQL.
//! - Start an explicit `Transaction` with `Client::transaction`. Execute typed or translated
//!   statements in it, set native read limits with `set_read_limits`, then `commit` or
//!   `rollback` the transaction.
//! - Inspect CRDT conflicts with `row_conflicts` and `row_conflict_values` on a `Client`
//!   or `Transaction`. `Client` also provides `row_conflicts_batch` and `resolve_row`.
//!
//! # Hosting
//!
//! - Open a `Database` with `in_memory`, `open_indexeddb`, `open`, or `open_existing`.
//!   With Redb, use `open_shared` or `open_shared_existing` for a named store on a
//!   `SharedHost`, or `open_replica` for a replica.
//! - With `server` and an embedded backend, serve queries with `serve_tcp`,
//!   `serve_tcp_with_tls`, `serve_tcp_with_mtls`, or `serve_unix` on Unix. Serving
//!   queries does not start synchronization.
//! - On Redb, use `fence_history_sync` to stop history synchronization for the handle,
//!   `retire_and_remove` to retire and remove its database, and `remove_retired` to
//!   retry removal of a retired file.
//!
//! # Sync sessions
//!
//! - Subscribe to local sync changes with `Database::sync_changes`, or to `IndexedDB`
//!   commits with `subscribe_commits`. On browser builds with `wasm,indexeddb`, read
//!   data under a commit revision guard with `inspect_commit_revision`.
//! - With `validated-history` on native builds, inspect or transfer units with
//!   `history_manifest`, `export_history`, `apply_history`, and `import_history`.
//!   Run a resource session with `exchange_resource_history`; use
//!   `serve_resource_history` or `serve_revisioned_resource_history` on Redb.
//!   Use `exchange_history` for a selected, validated exchange.
//! - With `validated-history` on `wasm32-unknown-unknown`, use
//!   `exchange_resource_history_memory` or `exchange_resource_history_memory_checked`.
//!   Callers supply transport, authorization, and remote wakeups. Local subscriptions
//!   do not replay remote commits.
//!
//! # Publication
//!
//! These operations use `validated-history`. Check each operation's backend requirements.
//!
//! - **Capture and stage:** `Database::pin_history` captures bounded history;
//!   `history_revision` reads its exact revision. `stage_history` reconciles two
//!   histories in private memory using a `HistoryRecord` policy for each table.
//!   Inspect `StagedHistory::units` or open the candidate with `into_memory_database`.
//!   Staging does not authorize publication or prove that either source is unchanged.
//! - **Initial restore:** use `initial_restore_is_eligible` and `initial_restore_tag`
//!   to inspect the destination. Use `restore_resource_history_memory` to restore to
//!   an eligible store. Use `replace_initial_restore_tag` or its checked variant
//!   `replace_initial_restore_tag_checked` to update the restore marker separately.
//! - **Publish or recover:** `publish_local_history` checks the local revision before
//!   applying the candidate. `publish_replica_stage` publishes an approved stage;
//!   `resolve_replica_publication` reads its receipt or cancels an uncommitted request.
//! - **Native Redb receiver:** `first_upload_is_eligible` and `receive_first_upload`
//!   handle the first upload. `receive_history_publication` accepts later publication;
//!   use `check_history_publication` or `resolve_history_publication` to check or resolve
//!   an uncertain outcome.
//!
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod api;
#[cfg(any(
    feature = "remote",
    feature = "postgres",
    feature = "redb",
    feature = "in-memory",
    feature = "sync",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
mod client;
#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    feature = "sync",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
mod database;
mod error;
#[cfg(all(
    feature = "sql",
    any(
        feature = "remote",
        feature = "postgres",
        feature = "redb",
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
mod migration;

#[cfg(all(
    feature = "sql",
    any(
        feature = "remote",
        feature = "postgres",
        feature = "redb",
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
pub use migration::{Migration, MigrationError, MigrationPhase, MigrationRecord, MigrationResult};

pub use api::*;
#[cfg(any(
    feature = "remote",
    feature = "postgres",
    feature = "redb",
    feature = "in-memory",
    feature = "sync",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
pub use client::{Client, Transaction};
#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    feature = "sync",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
pub use database::Database;
pub use error::{Error, ErrorKind};

#[cfg(feature = "validated-history")]
pub use database::{HistoryRecord, StagedHistory};
#[cfg(feature = "validated-history")]
pub use history;

#[cfg(feature = "redb")]
pub use engine_redb::SharedHost;

#[cfg(feature = "postgres")]
mod postgres;
#[cfg(feature = "postgres")]
mod postgres_statement;
#[cfg(feature = "postgres")]
pub use postgres_statement::PostgresStatement;
