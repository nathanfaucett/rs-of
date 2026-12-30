# 01: Run SQL files

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Spec: [SQL migration files for applications](../spec.md)

## What to build

A developer passes `.sql` files to `migrate` in Rust or TypeScript, on a client or in a transaction.

## Acceptance checks

- [ ] Rust `migrations![...]` and the TypeScript path-to-SQL map use one Rust parser. `2_` runs before `10_`. Invalid names and duplicate versions fail before any write.
- [ ] `transaction.migrate` in Rust and TypeScript runs pending files and never commits. After it fails part way, the transaction cannot commit.
- [ ] An IndexedDB test commits the schema and first row together. A rollback leaves the database empty and able to restore.
- [ ] The runner reads equal rows for one version as one row. A test imports history between two independently migrated databases, and `migrate` then applies nothing. Different SQL for one version still fails.
- [ ] The seven tests in `db/sql/tests` marked "pre-existing disabled test" run again. Six cover migrations. All seven pass today with `--ignored`.
- [ ] The TypeScript `Migration` interface is deleted. `.gitattributes` contains `*.sql text eol=lf`.
- [ ] Both SQL READMEs show the file form. Correct their statement that version gaps fail, and the "contiguous" comment in `packages/sql/src/migration.ts`. The runner accepts gaps.

## Scope and evidence

Change `db/sql`, `db/sql-wasm`, and `packages/sql`. Keep the table format and sync unchanged.

## Comments
