# 03: Validate imported File Entry metadata and peer identity

**What to build:** Enforce filesystem metadata invariants at the sync boundary and isolate persisted decode failures to the affected path. Reject malformed incoming metadata before it becomes visible, preserve atomic import behavior, and keep unrelated paths usable if a malformed value already exists. Require sync-capable browser handles to use a real Ed25519 peer identity instead of a placeholder default, and prove browser-authored metadata works on native Replicas.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync.

**Status:** ready-for-agent

Work status: resolved

- [x] Incoming File Entry values are validated for the filesystem schema and invariants, including File Entry identity, Content Revision, kind, mode, and provider identities, before import commits.
- [x] A malformed incoming snapshot set is rejected atomically with an error identifying the failing path; no part of that invalid set becomes visible.
- [x] A malformed value already present in a Replica does not make unrelated directory listing, rename, Residency verification, or revision lookup fail; errors identify only the affected path.
- [x] Sync-capable browser handles require a valid Ed25519 public-key peer id in the accepted encoding; the placeholder local default cannot be used to construct a synchronizing handle. An explicit local-only construction remains available.
- [x] Tests author metadata with the browser's hex Ed25519 peer identity, import it through Storage, and prove native Replicas can decode, list, read metadata, and fetch the associated content.
- [x] Non-key or wrong-encoding provider identities are rejected at the owning boundary rather than failing later during unrelated whole-replica operations.
- [x] Generic KV import and rollback semantics are not changed to implement filesystem-specific validation.
- [x] Focused filesystem and storage-server integration tests plus affected browser tests are run, with qualification limits recorded.

**Current evidence:** The review found raw KV documents imported without filesystem schema validation and whole-metadata scans failing on the first undecodable value. Existing Rust fixtures use valid Endpoint strings and Logger uses hex Ed25519 keys, which current iroh parsing accepts, so same-type tests do not cover placeholder or malformed identities. No application other than Logger was traced for this path.


## Comments

- Implemented on `fsb/03-validate-imported-file-metadata` from integration commit `f82682e0` (ticket 02). No migration, persisted-format change, or wire-version change. The unvalidated generic KV entry points retain their existing behavior. Browser sync now requires `FileSystem.open(root, { peerId })` with a lowercase hex Ed25519 public key; use a separate root with `FileSystem.openLocal(root)` for local-only data.
- TDD: the snapshot rollback test failed on the unmodified implementation. It passed after validation moved into the KV apply transaction. Tests cover delta rollback, persisted-entry isolation, and Storage rejection of placeholder and wrong-encoding providers. The Storage WebSocket test authors values with the browser's string/hex encoding, then checks metadata, listing, and uploaded bytes on the native `EndpointId` Replica. The standalone Chromium tests exercise the actual WASM bindings separately.
- Passed: `cargo test --locked -p file-system -p ofdb-kv --features ofdb-kv/redb`; `cargo test --locked -p storage-server --features sync --test filesystem_sync --test storage_replication_selection` (9 tests). Rust tests used `RUST_MIN_STACK=16777216`; two KV integration tests were ignored by their existing annotations. Rust formatting and `git diff --check` passed.
- Passed: `pnpm frontend:prepare`; filesystem package build, lint, type check, and Chromium (4 tests); SDK build, type check, and focused filesystem Chromium test; Logger direct-peer attachment Chromium suite (3 tests).
- Limits: strict focused Clippy is blocked by existing warnings in the filesystem and shared test code; non-strict focused Clippy completed with warnings. `just test` and `just crap` timed out during compilation. The full SDK browser suite failed in the KV owner and SQL peer tests; its filesystem owner test passed. Logger's real-Node photo test stopped at the setup-code field before sync on both attempts. A single browser-to-live-Node run and non-Chromium browsers are not qualified by this work.
