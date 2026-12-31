# 01: Run SQL files

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Spec: [SQL migration files for applications](../spec.md)

## What to build

A developer passes `.sql` files to `migrate` in Rust or TypeScript, on a client or in a transaction.

## Acceptance checks

- [x] Rust `migrations![...]` and the TypeScript path-to-SQL map use one Rust parser. `2_` runs before `10_`. Invalid names and duplicate versions fail before any write.
- [x] `transaction.migrate` in Rust and TypeScript runs pending files and never commits. After it fails part way, the transaction cannot commit.
- [x] An IndexedDB test commits the schema and first row together. A rollback leaves the database empty and able to restore.
- [x] The seven tests in `db/sql/tests` marked "pre-existing disabled test" run again. Six cover migrations. All seven pass today with `--ignored`.
- [x] The TypeScript `Migration` interface is deleted. `.gitattributes` contains `*.sql text eol=lf`.
- [x] Both SQL READMEs show the file form. Correct their statement that version gaps fail, and the "contiguous" comment in `packages/sql/src/migration.ts`. The runner accepts gaps.

## Scope and evidence

Change `db/sql`, `db/sql-wasm`, and `packages/sql`. Keep the table format and sync unchanged.

## Comments

Resolved on branch `feat/sql-migrations-01`. The parser is in `db/sql/src/migration_files.rs`.

These checks passed:

- `cargo fmt --all -- --check` and the same check in `db/sql-wasm`.
- `cargo test -p ofdb-sql` with `sql,in-memory`; `sql,in-memory,remote,server,redb`; `sql,redb,native-stage,postgres-wire`; and `sql,libsql,in-memory`.
- The PostgreSQL tests with `--include-ignored` and a disposable PostgreSQL 17 container.
- `cargo clippy --workspace --all-targets -- -D warnings`, and Clippy for `ofdb-sql-wasm` on `wasm32-unknown-unknown`.
- `@ofsdk/sql` `build`, `check`, `lint`, and all 88 browser tests. The 13 migration tests also passed against the packed package.
- `pnpm frontend:prepare` and `pnpm check:docs`.

Limits:

- The browser tests used a temporary Playwright configuration on port 8097, because another process used port 8091.
- The libSQL network test did not run. It needs an `sqld` server. The local-file libSQL tests passed.
- The full CRAP check did not run locally. CI owns it.
- Clippy with `--all-targets` and the `libsql` feature reports two `significant_drop_tightening` errors in code that this ticket did not change in `db/sql/tests/libsql.rs`. The workspace Clippy command does not enable that feature.
- The documentation check verifies the types of the Vite glob example. No Vite build ran it. Ticket 02 is the first real use.
