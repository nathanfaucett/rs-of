# 03 — Management desktop crate is outside the Cargo workspace

Status: needs-triage
Work status: open

Found during [verified documentation](../../documentation/spec.md). Documentation work did not change runtime or test code.

## Current evidence

`cargo metadata --manifest-path apps/management/src-tauri/Cargo.toml` fails. The manifest inherits workspace settings, but the root workspace neither lists nor excludes it.

## Acceptance checks

- [ ] The crate builds with Cargo from a clean checkout.

## Comments
