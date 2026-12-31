# 03 — Management desktop crate is outside the Cargo workspace

Status: needs-triage
Work status: resolved

Found during [verified documentation](../../documentation/spec.md). Documentation work did not change runtime or test code.

## Current evidence

`cargo metadata --manifest-path apps/management/src-tauri/Cargo.toml` fails. The manifest inherits workspace settings, but the root workspace neither lists nor excludes it.

## Acceptance checks

- [x] The crate builds with Cargo from a clean checkout.

## Comments

- The crate is now its own Cargo workspace with a lock file, as Password Manager is. The manifest also named a feature that `of-model` does not have.
- Its tests then exposed a shutdown race: the Management job could stop with a receive error when the Device worker closed first. The job now checks for shutdown first. All 21 library tests passed in ten of ten runs.
- `just test`, which CI runs, includes the library tests.
