# 02 — KV CLI TLS tests use a wrong fixture path

Status: needs-triage
Work status: resolved

Found during [verified documentation](../../documentation/spec.md). Documentation work did not change runtime or test code.

## Current evidence

`cargo test -p ofdb-kv-client-cli --all-features` passes four tests and fails two. `db/kv-client-cli/tests/cli.rs` joins `../../test-fixtures` to the crate directory. The fixtures are in `db/test-fixtures`.

## Acceptance checks

- [x] All six tests pass, and CI runs them with the `remote` and `redb` features.

## Comments

- The fixture path is now `../test-fixtures`. Six CLI tests and two unit tests pass. `just test`, which CI runs, includes them.
