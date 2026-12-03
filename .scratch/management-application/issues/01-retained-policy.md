# Migrate retained Management policy

Status: needs-triage

## Outcome

An existing Installation can move its operator Client and live administrative grants to the Management Application without resetting its data.

## Acceptance checks

- Bind the migration to the retained setup receipt and the exact operator Client.
- Preserve revoked grants, User identities, OAuth Client IDs, and Storage namespaces. Do not revive deleted authority.
- Verify existing Sessions, restart and exact retry, and Management Client listing through the real backend.

Fresh setup uses the Management Application. It does not alter completed Installations. This work advances M3 in `docs/goal.md`.
