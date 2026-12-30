# 06. Retain paired adapter checkpoints and classify terminal sync errors

Status: ready-for-agent

Work status: resolved

Blocked by: [02. Stream bounded KV continuations and enforce transport backpressure](02-bounded-continuations-and-transport-backpressure.md), [04. Unify durable commit signals and browser KV selective sync](04-unified-commit-signals-and-browser-kv-sync.md), [05. Resolve File System hierarchy conflicts and bound metadata I/O](05-filesystem-hierarchy-conflicts-and-bounded-metadata.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Reliable, bounded KV synchronization](../spec.md)

## What to build

Retain paired checkpoints across production Storage and File System sync adapters so idle and single-edit rounds stay proportional to changed keys, invalidate checkpoints on endpoint/scope/Selection/Replica changes, and propagate terminal capacity, malformed-frame, validation, and access errors cleanly so workers and browser clients stop blind transient retries.

## Acceptance checks

- [ ] In two-Node native Storage replication across multiple Users and Applications with 10× unrelated keys, an established idle round reads zero documents and a single-key edit on either the Initiator or the Responder visits only the edited key for both native KV and native Iroh File System metadata.
- [ ] Deselecting a Resource, revoking a Device or Resource Grant before batch commit, changing endpoints, or retiring/reopening a Replica invalidates paired checkpoints and blocks unauthorized batch publication.
- [ ] Signed-in Storage WebSocket File System sync and direct browser WebRTC File System sync preserve recoverable checkpoint progress across rounds, fall back safely when a checkpoint is missing or evicted, and pass two-Device sustained offline convergence (including directory/file conflicts and multi-range catch-up).
- [ ] Storage WebSocket close frames, native replication workers, and `packages/sdk` (`syncFailure`, `storage-fs-sync.ts`, `fs-sync.ts`) distinguish transient interruptions from permanent capacity, malformed-frame, validation, and access failures, parking permanent errors until local data or Selection changes instead of retrying in a loop.

## Scope and evidence

Owns `services/storage-server` (`database_protocol.rs`, `replication_runtime.rs`, `filesystem_transport.rs`, `router/filesystem_sync.rs`), `packages/sdk` (`sync-retry.ts`, `storage-fs-sync.ts`, `fs-sync.ts`), and contract/doc updates (`services/storage-service/docs/sync-architecture.md`, `fs/file-system/README.md`, `openapi/storage.json` if close codes or descriptions change). No migrations, no versions, out with the old in with the new: delete legacy broad-only adapter calls directly with no compatibility shims or protocol version negotiation. Non-goals: multihop mesh forwarding, managed browser KV WebSocket services, or remote erasure on revocation.

Current `database_protocol.rs` passes `&mut None` on every incoming KV stream, `filesystem_transport.rs` calls broad `exchange_ordered_metadata` every round, `filesystem_sync.rs` returns without specific close reasons on most errors, and `replication_runtime.rs` retries permanent limit errors on backoff timers.

## Comments

2026-12-30 qualification limits for the whole spec:

- A first signed-in restore without a checkpoint token compares all keys again after an interruption. A fix needs a wire change.
- Signed-in multi-range resume has a Rust WebSocket test, not a Chromium test.
- Two Logger sync tests (many small files, incremental revisions), one `pnpm check` error and one `pnpm lint` error fail on this work and on the base `main`.
- `just test` did not pass as one command under machine load. Its steps were run separately.
- Damaged-record error propagation in File System listing and the park/retry path for unavailable policy have no regression test.
