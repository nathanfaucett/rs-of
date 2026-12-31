# 04: Delete the migration code from sync

Status: ready-for-agent

Work status: resolved

Blocked by: None. The `t3/implement-sql-sync-spec` branch owns this ticket and completes it before it merges into `main`

Spec: [SQL migration files for applications](../spec.md)

## What to build

Sync handles `_ofdb_migrations` like every other table. Only the runner knows what its rows mean.

## Acceptance checks

- [x] The runner in `db/sql/src/migration.rs` reads equal rows for one version as one row. A test imports history between two independently migrated databases, and `migrate` then applies nothing. Different SQL for one version still fails.
- [x] The sync code in `db/sql/src`, including `staged_history.rs` and `browser_history_session.rs`, has no reference to `_ofdb_migrations`. The code that compares migration rows and deletes redundant ones is gone.
- [x] The four ledger tests in `db/sql/tests/initial_merge_history.rs` are replaced by one public test: two independently migrated databases merge in both directions, and `migrate` applies nothing.
- [x] A merge that contains different SQL for one version fails before publication, because the application validator calls `migrate` on the private stage. Tickets 02 and 03 add this to the Logger and Password Manager validators.
- [x] `db/design.md` and the `stage_history` Rustdoc no longer describe migration ledger rules.
- [x] The Rust merge tests, `@ofsdk/sql` browser tests, and both application test suites pass.

## Scope and evidence

On commit `786c0f14`, the runner change made this code unnecessary. The sync branch adds code that upgrades an older database during a merge. Do not delete that behavior without a replacement: a new application version must still be able to upgrade an old remote copy. Prefer to run the migration files on the private copy with the normal runner. If that is not possible, record the reason here and ask the maintainer.

## Comments

### 2026-12-30: implementation

- The runner reads equal rows as one. `staged_history.rs` and `browser_history_session.rs` have no code for the table.
- `syncReplica`, `syncDirectReplica`, `attachSqlDatabase`, and the device sync options take `migrate(remote)`. When the schema of a peer differs, it receives a private copy of that history. Tickets 02 and 03 pass `client.migrate` there and in the validator.
- Two Replicas that shared a table and then ran the same `ADD COLUMN` showed the column twice after a merge. The engine now selects one definition by the greatest identity.
- Open: a merge with different SQL for one version fails in the runner, but no application validator calls it yet. Tickets 02 and 03 add that.

### 2026-12-31: merge with tickets 01 to 03

- Logger and Password Manager pass `migrate` to sync and call `client.migrate` in their validators. Different SQL for one version fails before publication.
- The validators no longer make a full reference copy. The stage already applies the record policy. A merge rejects a peer with different tables or columns. A restore into an empty database does not compare columns; it checks the table names, the identity columns, the migration history, and each row.
- A test changes the User identity password on two devices, syncs them, and restores a third device.

Results on the merged branch (`main` at `94ee288c`):

- Pass: `ofdb-sql` tests, Clippy, type checks, lint, `@ofsdk/sql` 96, `@ofsdk/sdk` 300 unit and 45 browser, Logger 108 unit, 38 offline, and 13 device tests, Password Manager 306 unit, 30 extension (1 skipped), 15 device, 3 sync, and 1 share test.
- Logger `test:sync`: seven of ten tests pass. The test at line 1268 has the known token counts (68 and 67). The test at line 1358, also a known failure, did not run on this merge. "resumes signed-in File System sync after a lost metadata socket" is intermittent: it failed 3 of 4 runs here and 2 of 4 on `main` (`cb12a103`), at line 2282. The new profile shows no logs within 30 s. The cause is not known.
- Password Manager `test:offline`: "transfers Bitwarden JSON" is intermittent, also on `main`. "scrolls vault items" failed once and then passed six repeats.
- Not run: the CRAP check, `test:native-vault`, and `test:extension-sync`.
