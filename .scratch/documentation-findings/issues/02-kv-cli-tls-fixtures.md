# 02 — KV CLI TLS tests use a wrong fixture path

Status: needs-triage
Work status: open

Found during [verified documentation](../../documentation/spec.md). Documentation work did not change runtime or test code.

## Current evidence

`cargo test -p ofdb-kv-client-cli --all-features` passes four tests and fails two. `db/kv-client-cli/tests/cli.rs` joins `../../test-fixtures` to the crate directory. The fixtures are in `db/test-fixtures`.

## Acceptance checks

- [ ] All six tests pass, and CI runs them with the `remote` feature.

## Comments
