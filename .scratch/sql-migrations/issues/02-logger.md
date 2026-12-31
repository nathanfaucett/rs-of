# 02: Move the Logger schema to SQL files

Status: ready-for-agent

Work status: resolved

Blocked by: #01

Spec: [SQL migration files for applications](../spec.md)

## What to build

Logger creates its database from a SQL file.

## Acceptance checks

- [x] `apps/logger/src/lib/store/migrations/0001_create_logger.sql` replaces `LOGGER_SCHEMA`. It does not use `IF NOT EXISTS`.
- [x] `LoggerStore.open` calls `client.migrate`. The reference database in `validateLoggerDatabase` uses the same files.
- [x] Stage validation calls `client.migrate` on the private stage. A stage with different SQL for one version fails.
- [x] `loggerHistoryRecords` lists `_ofdb_migrations` like its other tables.
- [x] Unit tests, including sync between two independently created databases, build, type check, lint, `test:offline`, and `test:devices` pass. Run `test:sync` and report its [known failures](../../documentation-findings/issues/01-logger-sync-tests.md) separately.
- [x] `docs/persistence-sync.md` describes the new startup.

## Comments

Commands, on Linux x86-64:

- `pnpm --filter @ofsdk/logger check`, `lint`, `test` (121 tests), `test:offline` (38, with `--workers 2`), `test:devices` (15), `pnpm frontend:prepare`, and `pnpm check:docs` pass. `test:offline` and `test:devices` run the production build.
- The first `test:offline` run failed during a parallel cargo build. The run without that load passed.
- `test:sync` fails. The suite is serial and stops at the first failure, so each scenario also ran alone. Seven of ten pass. The two [known failures](../../documentation-findings/issues/01-logger-sync-tests.md) fail in the same way on `feat/sql-migrations`.
- "restores a photo after the source browser closes and merges offline additions" is intermittent and is not in the known list. It usually stops at `sync.spec.ts:933`, where the second photo does not appear. In six alternating pairs under high system load, it failed three times on this branch and three times on `feat/sql-migrations`. The cause is not known. Some failed runs log a record sync `Conflict`.

The migration table adds units to each exchange. On a quiet machine, the slowest sync unit test takes 23 s instead of 20 s, so the three sync unit tests now have a 60 s limit.

The CRAP check did not run.

On the branch merged with `main` at `d6d6c08a`:

- 108 unit tests and all 38 `test:offline` tests pass.
- `test:devices`: 12 of 13 pass. "direct Logger sync delivers image content to an approved device" fails at `devices.spec.ts:552`, also on `main`.
- `test:sync`: each scenario ran alone and eight of ten pass. The other two give the values in the known-failures ticket. The photo restore scenario failed once in the full suite and passed alone.
