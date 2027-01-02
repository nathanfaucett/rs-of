//! SQL queries and transactions use `Client`. Storage lifecycle, hosting, and history use
//! `Database`. The operations below require the corresponding backend and features.
//!
//! # Queries
//!
//! - Obtain an embedded handle with `Database::client`. For gRPC, use `Client::connect`,
//!   `connect_with_ca`, `connect_with_identity`, or `connect_unix`. For PostgreSQL, use
//!   `Client::connect_postgres`. For libSQL, use `Client::open_libsql` or
//!   `Client::connect_libsql`. Set an operation deadline with `Client::with_deadline`.
//! - Read the schema with `Client::schema` and run typed statements with `Client::execute`.
//!   Use `translate_and_execute`, `translate_and_execute_with_params`, or
//!   `translate_and_select` with a translator. With `sql`, use `execute_sql` for SQL text
//!   or `migrate` for explicit application migrations. `migrations!` reads them from SQL
//!   files. `PostgresStatement::translate`
//!   translates a typed statement to PostgreSQL SQL.
//! - Start an explicit `Transaction` with `Client::transaction`. Execute typed or translated
//!   statements in it, apply migrations with `migrate`, set native read limits with `set_read_limits`, then `commit` or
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
//! - With `postgres-wire`, use `Database::serve_postgres_wire` for the loopback
//!   PostgreSQL simple query subset.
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
//!   Use `exchange_history` for a selected, validated exchange.
//! - With `validated-history`, use `Database::history_session` for checked `exchange`
//!   on native and browser backends, or read-only `serve_pull` on native Redb.
//!   Callers supply transport, authorization, and remote wakeups. Local subscriptions
//!   do not replay remote commits.
//!
//! # Restore and publication
//!
//! Use `Database::history_session` for restore and guarded publication. On native Redb,
//! attach a first upload with `admit_first_upload`, then receive a first upload or
//! compare with `receive_publication`. `publication_receipt` looks up an exact durable
//! receipt; `resolve_publication` also cancels an uncommitted matching operation.
//! On in-memory and browser builds, `reconcile_replica` owns initial restore,
//! upload, compare, and recovery. Supply an authorized peer and application validation.
//!
//! Advanced callers can still capture or reconcile independent snapshots with
//! `Database::pin_history` and `stage_history`. Staging does not authorize publication
//! or prove that either source is unchanged.
//!
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod api;
#[cfg(any(
    feature = "remote",
    feature = "postgres",
    feature = "libsql",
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
        feature = "libsql",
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
        feature = "libsql",
        feature = "redb",
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
mod migration_files;

#[cfg(all(
    feature = "sql",
    any(
        feature = "remote",
        feature = "postgres",
        feature = "libsql",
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
    feature = "libsql",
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

#[cfg(all(feature = "validated-history", feature = "redb"))]
pub use database::ExclusiveHistory;
#[cfg(feature = "validated-history")]
pub use database::{HistoryRecord, HistorySession, StagedHistory};
#[cfg(all(
    feature = "validated-history",
    any(
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
pub use database::{
    HistoryReplicaChannel, HistoryReplicaPeer, ReplicaError, ReplicaIntent, ReplicaReceipt,
};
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

#[cfg(feature = "libsql")]
mod libsql_backend;
#[cfg(feature = "libsql")]
mod libsql_schema;
#[cfg(any(feature = "postgres", feature = "libsql"))]
mod sql_statement;
