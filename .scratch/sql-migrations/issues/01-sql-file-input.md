# 01: Accept SQL files as migration input

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Spec: [SQL migration files for applications](../spec.md)

## What to build

A developer writes `0001_create_entries.sql` and passes the files to `client.migrate` in Rust or TypeScript. Both languages use one parser and one runner.

## Acceptance checks

- [ ] `Migration::from_files` accepts `(path, sql)` pairs and follows the file name rules in the spec. An invalid name, version zero, a version above `u32`, or a duplicate version fails in the `Plan` phase before any write.
- [ ] `ofdb_sql::migrations![...]` embeds the listed files with `include_str!`. Paths are relative to the calling source file. A test uses the macro from outside `ofdb-sql`.
- [ ] `client.migrate(files)` in `@ofsdk/sql` accepts `Readonly<Record<string, string>>`. The WASM binding calls `Migration::from_files`. The TypeScript `Migration` interface and its JSON parser are deleted.
- [ ] A browser test and a Rust test apply the same files and read the same version, description, and fingerprint. `2_` runs before `10_`.
- [ ] `.gitattributes` contains `*.sql text eol=lf`.
- [ ] `db/sql/README.md` and `packages/sql/README.md` show the file form. Correct the text that says version gaps fail: the runner accepts gaps. Also correct the "contiguous" source comment in `packages/sql/src/migration.ts`.

## Scope and evidence

`db/sql`, `db/sql-wasm`, and `packages/sql` own this change. Keep the ledger format, phases, and per-version commits. Do not add a procedural macro, a build script, or a Vite dependency to `@ofsdk/sql`.

## Comments
