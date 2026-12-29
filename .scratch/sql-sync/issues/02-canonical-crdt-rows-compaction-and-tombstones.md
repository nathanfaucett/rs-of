# 02. Canonicalize CRDT row actors, summaries, compaction, and tombstones

Status: ready-for-agent

Blocked by: #01

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Give every SQL Replica unique Automerge actor identities, canonical heads-plus-metadata row digests, persisted per-row summary records, single-load row mutations, safe delta compaction, and bounded tombstone storage. Replace the old physical row storage format cleanly with no legacy decoder or data migration.

## Acceptance checks

- [ ] Delete `DocumentChangeKey::actor_id()` from `db/btree-automerge`. Require explicit Replica-unique `ActorId`s on all Automerge mutation paths (`encode_row`, `store_row`, `merge_row`, and conflict resolutions), and fix `merge_row` so any catalog schema-identity stamp and column write save in one chunk whose key hash matches its stored bytes.
- [ ] Define every Logical Row digest and `HistoryRevision` as `SHA-256(sorted_automerge_heads, canonical_row_metadata)`. Remove raw `AutoCommit::save()` byte hashing from `SyncStateUnit` so identical CRDT frontiers produce identical digests and `HistoryRevision`s regardless of merge or compaction order.
- [ ] Write `\0engine_columns` layout metadata only on row creation or when the active column layout changes, never on ordinary column `UPDATE`s. Verify that concurrent updates to distinct columns on two Replicas merge with zero Automerge conflicts.
- [ ] Persist an atomic per-row summary record (`heads`, `RowMetadata`, `delta_count`, `delta_bytes`) and read metadata/summaries inline during ordered B-tree range scans (`scan_rows`, `scan_row_states`, `observe_table_state`). Verify that `scan_rows` skips Automerge reconstruction on tombstoned rows and issues zero extra per-row metadata point-gets.
- [ ] Load each mutated row's `AutoCommit` document at most once per transaction (eliminating double load across `encode_row` and `merge_row`, and applying $C$ incoming changes for one row to one loaded document). Run safe snapshot compaction when threshold is crossed and `delta_count > 1`, preserving `RowMetadata`, avoiding self-deletion when heads match an existing snapshot key, and emitting zero logical invalidations on compaction-only rewrites.
- [ ] On `DELETE`, record the causal Tombstone in `RowMetadata` (retaining immutable primary-key and `stable` field identity claims for provenance checks) and prune superseded Automerge column-value chunks so deleting an oversized or long-edited row reclaims payload weight to $O(1)$ tombstone state.

## Scope and evidence

`db/btree-automerge`, `db/sql-engine`, `db/sql-engine-automerge`, and `db/sql-history` (`StateDigest` / `HistoryRevision`) own these changes. Fresh database files are required; do not add migration paths from the old physical record layout. Current code derives `ActorId` from row UUIDs during snapshot load, hashes raw deflate `save()` bytes in `SyncStateUnit::new`, rewrites `\0engine_columns` on every `UPDATE`, never compacts SQL row deltas, and retains full Automerge value history on deleted rows. Derived index maintenance and wire framing belong to tickets 03 and 04.
