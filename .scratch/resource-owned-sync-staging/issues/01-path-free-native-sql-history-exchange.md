# 01: Path-free native SQL history exchange

**What to build:** An opened native SQL `Database` owns its synchronization staging. Two authorized Devices with different Replica roots synchronize offline SQL edits without Storage supplying a staging directory.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [x] The high-level native SQL history-exchange operation no longer accepts a staging directory. The opened `Database` derives a private, attempt-unique stage from its exact Resource Replica under the configured Device root.
- [x] Storage's native SQL adapter supplies only the authorized Resource, transport, session role, limits, and execution checks. It does not choose a staging path for ordinary history exchange.
- [x] Two selected SQL Replicas with different roots converge concurrent offline edits through SQL history, retain the results after restart, and preserve the canonical per-Resource SQL files.
- [x] An unavailable, replaced, escaping, symlinked, or unwritable root fails the session explicitly. No stage or Resource content is written to a service-data directory, another Resource, a shared Node store, or a fallback temporary location.
- [x] In-memory and browser SQL retain bounded memory staging and expose no native path. Existing authorization rechecks, per-Resource serialization, history validation, Tombstones, and sync-wire behavior remain unchanged.
- [x] Focused public `ofdb-sql` and real native Storage tests cover path-free exchange, different roots, restart, concurrent edits, and unavailable roots. Tests observe public behavior and operator-visible writes rather than private stage filenames or engine tables.
- [x] No migration, compatibility overload, persisted-format version, wire version, legacy warning, or old staging-directory handling is added.

Advances M2: Single-Node encrypted synchronization and M3: Two-Device offline use and administration.

## Qualification

- The public SQL tests observed temporary files beside both Replicas, verified cleanup, and rejected missing, symlinked, replaced, and unwritable locations. The real DATA workflow rejected an unavailable root, merged offline edits, and reopened both canonical files. Escaping paths under concurrent filesystem changes were not tested.
- The in-memory exchange and Storage WebSocket tests passed. The browser sync WASM build passed; the real-browser flow was not run. No delivery or publication staging change is included.
- The full Storage library run passed 112 tests, failed three (two Management schema setup failures and one database lock failure), and ignored three. The SQL facade CRAP report flagged 14 functions above threshold and reported a coverage-scope mismatch.

## Staging merge follow-up

- The SQL client suite passed (19, one pre-existing ignore). It rejects missing, replaced, symlinked, and unwritable roots. `native_exchange_rejects_root_symlinked_after_protocol_starts` redirects the root after negotiation starts, with the original file linked into the unrelated destination. It gets a staging error, leaves both directory listings unchanged, and applies no history. The owner tests also cover a held-directory swap and lack of `O_TMPFILE` support.
- `ws_detached_root_fences_compare_waiting_for_writer` returned `ComparePublished` before the fix. It now aborts, does not recreate the root, and leaves history and the receipt unchanged. Restoring the same root permits the same operation to publish.
- The in-memory receiver enforces its session byte limit without applying history; a normal retry still converges. `cargo check --offline --locked -p ofdb-sql --lib --target wasm32-unknown-unknown --features indexeddb,wasm,sql` passed. The browser owner still owns the live Chromium qualification in ticket 04.

## Merge qualification

Work status: resolved. Root replacement and detachment during exchange and publication fail without applying staged history. The bounded in-memory test and browser WASM build passed.
