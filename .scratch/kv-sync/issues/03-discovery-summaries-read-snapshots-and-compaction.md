# 03. Cut discovery replay, unblock writers, and compact physical history

Status: ready-for-agent

Work status: resolved

Blocked by: [01. Guarantee monotonic Generations and atomic delta imports](01-generation-monotonicity-and-atomic-import.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Reliable, bounded KV synchronization](../spec.md)

## What to build

Make KV discovery, range scans, local mutations, and physical storage proportional to changed data and bounded history. Allow local Redb writes to commit while read-only sync discovery or scans run, and stop repeated syncs and local edits from duplicating full snapshots or growing per-edit Automerge actor tables.

## Acceptance checks

- [ ] Broad and selected comparisons check latest Generation and compact head summaries before reconstructing Automerge documents or listing change hashes; matching keys do zero document reconstructions and send zero change hashes, while changed keys avoid linear `Vec::contains` scans and omit losing Generations.
- [ ] Discovery, export, and public `Database` scans (`scan`, `scan_prefix`, `scan_all`) use read-only backend snapshots and release handles before network I/O; pausing a dedicated Redb discovery or scan at a test gate does not block a concurrent write to another key, while the paused read still sees one consistent snapshot.
- [ ] `read_page` with `limit = 1` followed by a large-history key does not reconstruct the excluded key, IndexedDB range pages enforce both byte and record limits, and broad scans retain only visible `Value` results instead of every `AutoCommit` document.
- [ ] Across 100 and 1,000 edits on one key (locally and with sync after every edit), `set` and `delete` reconstruct the document once, reuse one non-peer-shared random `ActorId` per open store handle so the actor table does not grow per edit, apply remote changes without writing a full snapshot on every sync or known-delta replay, and compact redundant physical records safely without `run_compaction` deleting an already-compacted replacement key.

## Scope and evidence

Owns `db/btree-automerge`, `db/btree-redb`, `db/btree-indexeddb`, `db/kv-store`, and `db/kv` read transactions and physical compaction. No migrations, no versions, out with the old in with the new: rewrite physical record handling directly with no storage format versions, migrations, or legacy readers, and discard old development stores if physical layouts change. Non-goals: multi-peer Automerge history truncation that drops native change lineage.

Current discovery and scans open write transactions (holding dedicated Redb writer admission) and reconstruct every selected document, local writes reconstruct twice and allocate a fresh random `ActorId` on every `set` and `delete`, changed imports always insert a full snapshot, and `run_compaction` inserts the replacement before deleting all prior keys (removing its own output if the snapshot key already existed).
