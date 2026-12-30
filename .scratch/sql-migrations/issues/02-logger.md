# 02: Move the Logger schema to SQL files

Status: ready-for-agent

Work status: open

Blocked by: #01

Spec: [SQL migration files for applications](../spec.md)

## What to build

Logger creates its database from a SQL file.

## Acceptance checks

- [ ] `apps/logger/src/lib/store/migrations/0001_create_logger.sql` replaces `LOGGER_SCHEMA`. It does not use `IF NOT EXISTS`.
- [ ] `LoggerStore.open` calls `client.migrate`. The reference database in `validateLoggerDatabase` uses the same files.
- [ ] Stage validation calls `client.migrate` on the private stage. A stage with different SQL for one version fails.
- [ ] `loggerHistoryRecords` lists `_ofdb_migrations` like its other tables.
- [ ] Unit tests, including sync between two independently created databases, build, type check, lint, `test:offline`, and `test:devices` pass. Run `test:sync` and report its [known failures](../../documentation-findings/issues/01-logger-sync-tests.md) separately.
- [ ] `docs/persistence-sync.md` describes the new startup.

## Comments
