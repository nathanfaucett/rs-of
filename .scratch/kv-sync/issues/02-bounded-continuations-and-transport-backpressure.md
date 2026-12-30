# 02. Stream bounded KV continuations and enforce transport backpressure

Status: ready-for-agent

Work status: resolved

Blocked by: [01. Guarantee monotonic Generations and atomic delta imports](01-generation-monotonicity-and-atomic-import.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Reliable, bounded KV synchronization](../spec.md)

## What to build

Let Replicas with many offline edits, large single-key snapshots, long selected key lists, or more than 65,536 keys and Tombstones converge across bounded frames and ranged sessions without stalling, failing single-frame document limits, or closing WebRTC transports on bursts above 2 MiB. Delete all KV and File System metadata protocol version fields and version envelopes cleanly instead of bumping versions or keeping legacy negotiation.

## Acceptance checks

- [ ] Frame sizing uses one terminating rule across all message types and converges across 1-byte-adjacent frame limits at varint length transitions (including 127/128-item boundaries).
- [ ] Twenty or more offline edits on one Generation, multi-frame supported snapshots, and multi-frame `Selection` key lists converge at the same frame limit that admits a single edit; an item exceeding declared single-item limits fails with a permanent capacity error while keeping local reads, local writes, and smaller Resources usable.
- [ ] A Resource with more than 65,536 keys (including Tombstones) reconciles in bounded key ranges across session limits and resumes forward progress after interruption before apply, after commit, and before receipt without repeating completed prefixes or restoring deleted keys.
- [ ] When a local write deletes and recreates a key between discovery and export, export transfers the newer Generation (or records a pending continuation) instead of silently skipping the key; staged fragment receipts remain distinct from durable committed batch receipts.
- [ ] `db/kv-wasm`, Rust KV, Storage, File System metadata, and `packages/sdk` `peer-frames` share an effective `1 MiB` frame ceiling, and `frameConnection.send` paces bursts above `2 MiB` with `bufferedamountlow` backpressure instead of closing the `RTCDataChannel`.
- [ ] `VERSION`, `Message::Hello { version }`, `Error::UnsupportedVersion`, `FILESYSTEM_SYNC_PROTOCOL_VERSION` (including its 1-byte frame prefix), `Error::UnsupportedSyncProtocolVersion`, and `METADATA_SCOPE_VERSION` are deleted outright rather than bumped, with no legacy wire path or fallback.

## Scope and evidence

Owns `db/kv/src/history/`, `db/kv-wasm/src/kv_sync.rs`, `fs/file-system/src/ordered.rs` envelope removal, and `packages/sdk/src/peer-frames.ts` and `fs-sync.ts`. Account for decoded messages, inventories, candidate reconstruction, export buffers, and recovery staging on both peers. Separate retryable transport interruption from permanent capacity, malformed-frame, validation, and access errors. No migrations, no versions, out with the old in with the new: replace all affected Rust and TypeScript callers together. Non-goals: whole-session global transaction atomicity or File System file-byte RPC redesign.

Current `send_inventory` oscillates forever at varint length boundaries (reproduced at 130 edits and a 4,122-byte frame limit), `KvChanges` and `KvSnapshot` require one frame per Generation (reproduced with 20 small edits at 512 bytes), manifests cap at 65,536 documents or 64 MiB before transfer, `send_direction` silently skips a key replaced from `G1` to `G2` after discovery, `db/kv-wasm` defaults to 8 MiB frames, and `peer-frames.ts` closes the channel when `bufferedAmount` exceeds 2 MiB.
