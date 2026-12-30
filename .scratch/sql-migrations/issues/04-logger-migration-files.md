# 04: Move the Logger schema to migration files

Status: ready-for-agent

Work status: open

Blocked by: #01, #02, #03

Spec: [SQL migration files for applications](../spec.md)

## What to build

Logger opens, writes, and synchronizes from a schema in SQL files. The User sees no change on a new profile.

## Acceptance checks

- [ ] `apps/logger/src/lib/store/migrations/0001_create_logger.sql` contains the current tables and indexes without `IF NOT EXISTS`. `LOGGER_SCHEMA` is deleted.
- [ ] One module exports `loggerMigrations` from the Vite glob. `LoggerStore.open` checks `schemaState` and calls `client.migrate` for `empty` or `pending`.
- [ ] For `newer`, Logger tells the User to update the app. For an unsupported database, it stops without a change to the data.
- [ ] `validateLoggerDatabase` requires the `current` state in addition to its record checks. Its in-memory reference uses the same migrations.
- [ ] `loggerHistoryRecords` contains only Logger tables.
- [ ] Unit tests cover open, reopen, concurrent offline edits, and sync between two independently created databases.
- [ ] The app build, unit tests, type check, lint, `test:offline`, and `test:devices` pass.
- [ ] `test:sync` runs. Report its [known failures](../../documentation-findings/issues/01-logger-sync-tests.md) separately.
- [ ] `docs/persistence-sync.md` describes the new Logger startup. `apps/logger/README.md` tells developers to reset old local and Storage data.

## Scope and evidence

Keep row decoders, record rules, database names, and startup timing. Current development databases are not converted.

## Comments
