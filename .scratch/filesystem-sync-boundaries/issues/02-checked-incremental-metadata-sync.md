# 02: Replace metadata gossip with checked incremental sync

**What to build:** Replace the filesystem full-state snapshot broadcast with the existing checked KV history session protocol. Use hello/version negotiation, selection, inventory, deltas, and bounded snapshot batches rather than exporting every metadata entry on every change. Storage applies its existing KV frame and batch limits and preserves per-frame, per-operation, and pre-apply authorization. Users with large File Systems can reconnect and converge incrementally instead of hitting a permanent metadata-size ceiling.

**Blocked by:** 01 — Require explicit policy for every sync executor.

**Status:** ready-for-agent

- [ ] A File System whose metadata exceeds the former 1 MiB single-frame ceiling synchronizes successfully between Replicas, including first contact and late joiners.
- [ ] Reconnect after local changes exchanges incremental history rather than the full metadata set; wire-level tests use bounded frames and bounded batches.
- [ ] Offline edits on both Replicas, deletions, tombstones, and late-joiner restore converge through the same canonical KV reconciliation used by the existing history protocol.
- [ ] Old filesystem gossip protocol peers are rejected explicitly; no legacy protocol path or migration shim remains.
- [ ] Native Device approval, exact Selection tuples, local-copy checks, WebSocket namespace/token rechecks, and mode gates remain enforced at connection, frame, and apply boundaries.
- [ ] Mid-stream revocation and failed apply batches leave no newly visible unauthorized mutation; earlier valid committed progress remains intact.
- [ ] Content fetch, upload, download, and revision-bound file sessions continue through their authorized paths; metadata completion is not reported as Full content availability.
- [ ] Storage-configured frame and batch limits apply consistently to filesystem and KV exchanges.
- [ ] Documentation names the new filesystem sync protocol version and changed qualification; obsolete gossip code and documentation are removed.
- [ ] Focused crate and storage-server integration tests, curated Rust checks, Clippy, and affected real-owner tests are run, with all limits recorded.

**Current evidence:** Current metadata sync exports the latest snapshot for every key on each local change and connection, encodes the complete set into one frame capped at 1 MiB, and ends the session when that frame cannot be encoded. The KV history protocol already provides checked, batched, incremental exchange and is the reuse target. This review did not measure a production file-count threshold or run convergence tests.
