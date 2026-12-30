# 04: Delete the migration code from sync

Status: ready-for-agent

Work status: open

Blocked by: #01, and the merge of the `t3/implement-sql-sync-spec` branch, which changes the same code

Spec: [SQL migration files for applications](../spec.md)

## What to build

Sync handles `_ofdb_migrations` like every other table. Only the runner knows what its rows mean.

## Acceptance checks

- [ ] `db/sql/src/staged_history.rs` has no reference to `_ofdb_migrations`. The code that compares migration rows and deletes redundant ones is gone.
- [ ] The four ledger tests in `db/sql/tests/initial_merge_history.rs` are replaced by one public test: two independently migrated databases merge in both directions, and `migrate` applies nothing.
- [ ] A merge that contains different SQL for one version fails before publication, because the application validator calls `migrate` on the private stage. Logger and Password Manager validators do this.
- [ ] `db/design.md` and the `stage_history` Rustdoc no longer describe migration ledger rules.
- [ ] The Rust merge tests, `@ofsdk/sql` browser tests, and both application test suites pass.

## Scope and evidence

On commit `786c0f14`, the runner change from ticket 01 made this code unnecessary. The sync branch adds code that upgrades an older database during a merge. Do not delete that behavior without a replacement: a new application version must still be able to upgrade an old remote copy. Prefer to run the migration files on the private copy with the normal runner. If that is not possible, record the reason here and ask the maintainer.

## Comments
