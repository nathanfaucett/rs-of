# 04: Support directory Residency promotion through sync

**What to build:** Make the sync facade promote a directory subtree to Full Residency by fetching every descendant File Entry's missing current Content Revision through the authorized provider path before applying the rule. Single-file promotion and Passthrough demotion keep their current behavior. Users can materialize a whole subtree for offline work without manually fetching each file.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync.

**Status:** ready-for-agent

Work status: resolved

- [x] Promoting a directory with locally missing descendant content fetches each missing current revision and then applies Full Residency to the directory rule.
- [x] Empty directories and directories whose content is already retained promote successfully without a provider request.
- [x] A missing provider, denied operation, stale revision, or failed transfer leaves the previous Residency rule unchanged; no partial rule is applied. Digest mismatch detection and its test are tracked in ticket 05.
- [x] Content already fetched before a later failure may remain locally retained, but it does not become visible as a different File Entry revision and does not change Residency.
- [x] Single-file promotion, longest-prefix Residency rules, Passthrough demotion, and reference-aware content eviction behave as before.
- [x] Tests cover multiple descendants, nested directories, concurrent provider changes between reads, empty directories, and a replica with no reachable provider.
- [x] Documentation states that promotion is explicit content materialization; it does not add automatic FUSE materialization, Passthrough mounts, or background whole-replica downloads.
- [x] Focused filesystem integration tests and affected storage-server/FUSE checks are run, with limits recorded.

**Current evidence:** The sync facade currently fetches the exact path before changing its rule, but content lookup rejects directories as non-files, so directory promotion always fails. No production caller was found; Storage sets root Residency directly. This is a latent public-API bug, not a reported production outage.


## Comments

- Implemented from integration base `51325ac9`. Promotion snapshots the scoped entries, fetches missing revisions, and checks metadata and local content before applying one rule. Incoming metadata apply uses the same execution lock as the final check. No lock is held while waiting for a provider. No persisted data, wire format, or migration change.
- Red: the new public integration test failed with `IsDirectory` on the base. Green: nested and empty directories, retained content without a provider, an unreachable provider, single-file promotion and demotion, denied publication, failed reads, provider revision changes between file transfers, and a metadata import during promotion. Failure checks preserve the old rule, more specific rules, and File Entry revisions.
- Passed `cargo test -p file-system -p file-system-fuse --all-targets`, the final focused `residency_promotion` test, both ignored Linux suites (`linux_mount` and `linux_hardening`, serial), `cargo test -p storage-server --test filesystem_sync --test storage_replication_selection` (9 tests; first build timed out, retry passed), and `cargo test -p ofdb-kv --features in-memory,redb` (two tests remained ignored).
- Browser WASM compiled with `cargo check -p file-system --target wasm32-unknown-unknown --features browser`; no browser runtime test. Focused Clippy completed with warnings; `-D warnings` failed on existing lints in ordered sync and shared test code. No full workspace `just test`, CRAP check, or broader platform qualification. Digest verification is not implemented here.
