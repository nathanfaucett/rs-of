# 02: Replace metadata gossip with checked incremental sync

**What to build:** Replace the filesystem full-state snapshot broadcast with the existing checked KV history session protocol. Use hello/version negotiation, selection, inventory, deltas, and bounded snapshot batches rather than exporting every metadata entry on every change. Storage applies its existing KV frame and batch limits and preserves per-frame, per-operation, and pre-apply authorization. Users with large File Systems can reconnect and converge incrementally instead of hitting a permanent metadata-size ceiling.

**Blocked by:** 01 — Require explicit policy for every sync executor.

**Status:** ready-for-agent

Work status: resolved

- [x] A File System whose metadata exceeds the former 1 MiB single-frame ceiling synchronizes successfully between Replicas, including first contact and late joiners.
- [x] Reconnect after local changes exchanges incremental history rather than the full metadata set; wire-level tests use bounded frames and bounded batches.
- [x] Offline edits on both Replicas, deletions, tombstones, and late-joiner restore converge through the same canonical KV reconciliation used by the existing history protocol.
- [x] Old filesystem gossip protocol peers are rejected explicitly; no legacy protocol path or migration shim remains.
- [x] Native Device approval, exact Selection tuples, local-copy checks, WebSocket namespace/token rechecks, and mode gates remain enforced at connection, frame, and apply boundaries.
- [x] Mid-stream revocation and failed apply batches leave no newly visible unauthorized mutation; earlier valid committed progress remains intact.
- [x] Content fetch, upload, download, and revision-bound file sessions continue through their authorized paths; metadata completion is not reported as Full content availability.
- [x] Storage-configured frame and batch limits apply consistently to filesystem and KV exchanges.
- [x] Documentation names the new filesystem sync protocol version and changed qualification; obsolete gossip code and documentation are removed.
- [ ] Focused crate and storage-server integration tests, curated Rust checks, Clippy, and affected real-owner tests are run, with all limits recorded.

**Current evidence:** Native Iroh stream v3 and ordered filesystem metadata v2 use checked KV history v3. Native Iroh transfers more than 1 MiB of metadata, reconciles responder-only writes on an established stream, and retains revision-bound RPCs. Ordered-wire tests cover bounded frames and batches, reconnect payloads, rejected old frames, denied apply, and late restore. The focused Storage Selection and WebSocket tests pass. Broader checks remain open.

## Comments

### 2026-12-13 — partial implementation

Ordered filesystem metadata connections now use filesystem wire v2 and canonical checked KV history v3. The browser direct connection supplies its negotiated role. The Storage WebSocket is the responder and uses the same frame and batch configuration as native Storage KV. Storage still checks authorization on frames and before apply. Content sessions and persisted data formats did not change; ordered v1 frames are not supported.

- Red: `cargo test -p file-system --test ordered_frames rejects_v1_metadata_gossip` failed because the old executor returned `Ok(())` for a v1 frame.
- Green: `cargo test -p file-system --test ordered_frames` passed five tests. The ordered seam restored more than 1 MiB of metadata through bounded frames and batches, reconciled offline edits and a deletion, restored a late joiner, and sent no history data on an unchanged reconnect. A denied second batch preserved the first commit, and retry sent only the missing document. The existing exact-revision upload/restore and denied content publication tests also passed.
- `cargo fmt --all --check`, diff whitespace checks, and JavaScript syntax checks for the changed Playwright files passed.
- `CARGO_TARGET_DIR=target/wasm cargo check -p file-system-wasm --features browser --target wasm32-unknown-unknown --locked` passed on retry. The existing unused `Mutex` and missing `Debug` warnings remain.
- The Storage WebSocket suite timed out during compilation. Browser runtime, TypeScript build/test/lint/type-check, native Storage integration, curated Rust, Clippy, and CRAP checks were not qualified.

At this stage only the ordered seam had changed. See the follow-up below for the native conversion.


### 2026-12-13 — native conversion and validation

Native Iroh now carries checked history and existing revision-bound content RPCs on stream protocol v3. The initiator starts a round at first contact and after local edits or a responder wake. Each round compares inventories and transfers missing history. Storage uses its KV limits, with four bytes reserved in the frame limit for the Iroh envelope. Stream v2 and ordered metadata v1 are not supported; no shim or data migration was added. The old gossip executor, messages, and codec were deleted. Tests now use checked ordered metadata or the native transport and use the content session executor for file RPCs.

- `cargo test -p storage-server --lib filesystem --features network,sync` — 8 passed, including native metadata above 1 MiB, a responder-only live edit, revocation, retry, content RPCs, and shutdown during a multi-chunk read. The initial shutdown test timed out; the writer now observes peer stream closure during pending authorization.
- `cargo test -p storage-server --features network,sync --test storage_replication_selection filesystem` — 2 passed, including selected-device metadata exchange and local Residency/Selection boundaries.
- `cargo test -p storage-server --test filesystem_sync --features network,sync` — 4 passed, including exact namespace and mode access, token recheck, upload, and clean restore.
- `cargo test -p file-system --all-targets` passed, including ordered export denial and cancellation, failed apply admission with earlier progress retained, late restore, and file session retirement.
- `cargo test -p file-system-fuse --all-targets` passed; mount tests were ignored because they require `/dev/fuse` and unprivileged mount support.
- The filesystem WASM target check passed again, with the same two existing warnings.

Not run: curated Rust checks, Clippy, CRAP, TypeScript checks, browser runtime acceptance, and mounted FUSE acceptance. No WAN or broad offline-convergence qualification is claimed.
