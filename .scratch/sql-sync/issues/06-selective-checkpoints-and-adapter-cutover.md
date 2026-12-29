# 06. Wire per-peer selective checkpoints and suppress echo sync across adapters

Status: ready-for-agent

Blocked by: #03, #04, #05

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Cut over native Storage replication, Storage WebSocket SQL sync, `@ofsdk/storage-sync-client`, `@ofsdk/sql` (`directReplica`), and `@ofsdk/sdk` (`watchSqlSync`) to the new SQL sync protocol. Retain per-peer selective checkpoints on both Initiator and Responder roles, suppress echo sync rounds on remote-applied and metadata commits, and qualify end-to-end browser and multi-Device workflows.

## Acceptance checks

- [ ] Cut over `services/storage-server` (native Iroh database streams and `/storage/sync/ws`), `packages/storage-sync-client`, `packages/sql` (`directReplica`), and `packages/sdk` (`watchSqlSync`) to the new SQL sync framing and protocol, rejecting legacy peers explicitly and consuming only the public `ofdb-sql` `Database` and `Client` facades.
- [ ] Wire `Database::committed_invalidations` and retain per-peer `ChangeSubscription` / frontier checkpoints across sessions for **both** Initiator and Responder roles in native Storage replication, signed-in WebSocket sync (persisting replica/frontier bindings across browser reloads), and `directReplica` sessions. Map zero-change pending work to an empty selection so established idle rounds read 0 Automerge documents and transfer minimal control bytes.
- [ ] Suppress outbound sync wakeups on `RemoteSync` and `LocalMetadata` commits in both `StorageReplicationRuntime` and `watchSqlSync`, and return/store the post-publication remote watermark on browser uploads so neither local uploads nor incoming remote changes schedule a redundant bounce-back sync session.
- [ ] Qualify end-to-end workflows with real-backend tests: two-Device native offline edit and convergence under exact Device Selection and revocation; Password Manager and Logger Chromium upload, cold restore, rolling migration upgrade, concurrent editing during sync, and split-envelope protection; and direct WebRTC browser peer sync without double full-DB transfers.
- [ ] Update `db/design.md`, `services/storage-service/docs/sync-architecture.md`, `services/storage-server/REPLICATION.md`, `README.md`, and `openapi/storage.json` (plus generated Rust and TypeScript clients if HTTP/WS contracts changed) to reflect implemented behavior, with zero links to `.scratch` or `.tmp`.

## Scope and evidence

`services/storage-server`, `services/storage-service`, `packages/storage-sync-client`, `packages/sql`, `packages/sdk`, `openapi/`, and stable context docs own these changes. Preserve Resource `(User subject, Application)` namespace rules, Resource Grants, and exact Device Selection checks through batch publication. Current native replication passes `&mut None` on Responder streams, calls `Uuid::from_slice` on 51-byte physical `DocumentChangeKey`s, maps empty work to `SyncSelection::All`, bounces every received commit back to the sender, loses browser `established` state on reload, hardcodes `established: undefined` in `directReplica`, and samples pre-upload watermarks in `watchSqlSync`.
