# 01: Path-free native SQL history exchange

**What to build:** An opened native SQL `Database` owns its synchronization staging. Two authorized Devices with different Replica roots synchronize offline SQL edits without Storage supplying a staging directory.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] The high-level native SQL history-exchange operation no longer accepts a staging directory. The opened `Database` derives a private, attempt-unique stage from its exact Resource Replica under the configured Device root.
- [ ] Storage's native SQL adapter supplies only the authorized Resource, transport, session role, limits, and execution checks. It does not choose a staging path for ordinary history exchange.
- [ ] Two selected SQL Replicas with different roots converge concurrent offline edits through SQL history, retain the results after restart, and preserve the canonical per-Resource SQL files.
- [ ] An unavailable, replaced, escaping, symlinked, or unwritable root fails the session explicitly. No stage or Resource content is written to a service-data directory, another Resource, a shared Node store, or a fallback temporary location.
- [ ] In-memory and browser SQL retain bounded memory staging and expose no native path. Existing authorization rechecks, per-Resource serialization, history validation, Tombstones, and sync-wire behavior remain unchanged.
- [ ] Focused public `ofdb-sql` and real native Storage tests cover path-free exchange, different roots, restart, concurrent edits, and unavailable roots. Tests observe public behavior and operator-visible writes rather than private stage filenames or engine tables.
- [ ] No migration, compatibility overload, persisted-format version, wire version, legacy warning, or old staging-directory handling is added.

Advances M2: Single-Node encrypted synchronization and M3: Two-Device offline use and administration.
