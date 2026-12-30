# 01. Guarantee monotonic Generations and atomic delta imports

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Reliable, bounded KV synchronization](../spec.md)

## What to build

Let a User recreate a deleted KV key immediately in the same millisecond or after importing a Tombstone from a Device with an ahead clock, while keeping deterministic UUIDv7 Generation ordering across offline peers. Keep the existing live value and open transaction untouched when an incoming newer Generation delta has missing dependencies. Remove `"format_version"` from KV Automerge documents directly instead of maintaining versioned document checks.

## Acceptance checks

- [ ] With a frozen clock, repeated `set`, `delete`, and `set` cycles on one key succeed deterministically and allocate strictly increasing valid UUIDv7 Generations.
- [ ] After importing a Tombstone whose Generation timestamp is one hour ahead of the local clock, local `set` recreates the key with a greater Generation; the new value survives reopen, wins reconciliation on reconnect, and ignores replayed older Generations.
- [ ] Importing a newer Generation delta with a missing dependency returns `MissingDependencies` without deleting the current Generation, mutating staged writes in the open `KvTransaction`, or publishing a commit invalidation.
- [ ] `"format_version"` fields and checks are deleted from KV documents with no migration layer or fallback reader; concurrent map, list, scalar, Tombstone-wins-within-Generation, and read-time expiry semantics pass across `ofdb-kv-store` and `ofdb-kv`.

## Scope and evidence

Owns `db/kv-store` (`store.rs`, `value_document.rs`) and `db/kv` (`database.rs`) Generation allocation and `import_changes` validation order. No migrations, no versions, out with the old in with the new: delete `"format_version"` outright and discard/recreate development stores if the document layout changes. Non-goals: wire continuations (Ticket 02), physical compaction (Ticket 03), and cross-peer Tombstone garbage collection.

Current source strips the UUIDv7 monotonic counter via `Uuid::now_v7().get_timestamp()`, rejects `set` when `next <= previous` (reproduced with a one-hour skewed Tombstone), and calls `remove_key_generations` before checking delta dependencies.
