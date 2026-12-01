# 14: Verify the single-contract cleanup

**What to build:** The completed cleanup is qualified across all touched owners. Confirmed old paths are absent, current behavior works, and documentation describes only the current contracts.

**Blocked by:** 01 — Require the exact current Management administrator recipe; 02 — Require exact unified OAuth Client registrations; 03 — Use one filesystem metadata representation; 04 — Remove the SQL Error compatibility alias; 05 — Delete dead synchronization artifacts and guidance; 06 — Remove legacy Join POST journal recovery; 07 — Restrict IdP setup and reset to current private-attempt state; 08 — Initialize Password Manager with one current vault schema; 09 — Initialize services with the complete current schema; 10 — Remove SQL direct-peer push synchronization; 11 — Remove KV push synchronization and the shared push protocol; 12 — Move Storage consumers to the current generated contract; 13 — Remove duplicate generated Storage contracts

**Status:** ready-for-agent

**Work status:** resolved

- [x] A final source audit finds none of the confirmed legacy branches, aliases, parallel protocols, or dead artifacts.
- [x] No new migration, version-dispatch, compatibility shim, or replacement glue was introduced.
- [x] All affected focused Rust and TypeScript checks, feature-appropriate Clippy checks, and generated-contract checks pass.
- [x] Applicable fresh-Create, restart, Join, Password Manager, and synchronization real-backend scenarios pass.
- [x] Documentation and tests contain no positive requirement for removed behavior; negative rejection coverage remains.
- [x] Any pre-existing or environment qualification limit is recorded precisely, with no unrun check claimed as passed.

## Comments

Resolved. Final source audit and integrated qualification completed. Fresh Create/restart, Join, Password Manager, synchronization, generated contracts, and focused checks passed. Remaining failures and limits are recorded in .tmp/legacy-cleanup-final-validation.md.
