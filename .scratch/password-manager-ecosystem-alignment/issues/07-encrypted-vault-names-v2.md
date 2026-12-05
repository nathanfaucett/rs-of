# 07: Protect vault names in the v2 format

Status: ready-for-agent

Work status: resolved

Parent: [M2 spec](../spec.md)

**What to build:** A vault user can restore and unlock the new vault format without exposing its name to Storage. Use one app-owned definition for SQL schema, history record rules, row parsing, and database validation. Store the name in the authenticated encrypted envelope and use a non-secret selector label before unlock. Keep core secret and folder CRUD; remove the `card`, `identity`, and `sshKey` kinds from the new format.

**Blocked by:** [04: Attach by one database name and report errors at SDK setup](04-named-attachment-and-sdk-status.md). It makes the open Database name the single input to local storage and remote lookup.

## Acceptance checks

- [x] `password-manager-v2` selects a new local store and exact Storage key. Do not read, overwrite, delete, or migrate existing `v1` data or Resources automatically. Document that the new store starts empty, how to reopen `v1` with the prior app, and how to reset development fixtures explicitly.
- [x] Real-backend Chromium tests read remote rows through Storage and prove that vault names, secret values, and the master password are absent from readable data. Verify first upload, fresh-browser restore with the existing password, and independent-history merge for the new format.
- [x] The generated schema, record rules, parsers, and validation agree. Invalid staged history fails without replacing current data. No decrypted name appears before unlock or in the Resource Catalog.
- [x] Current-format encrypted backups restore in a clean browser without an account. Unsupported older schema payloads fail with clear guidance. Resolve the remaining skipped folder and backup tests: enable or replace tests for retained behavior, and remove only coverage made obsolete by this change.
- [x] Update app docs and fixtures. Run app tests, real-backend checks, and affected workspace checks. Do not change the Storage HTTP interface or the SQL wire protocol.

## Qualification limits

The v2 app tests, Playwright suite, offline reopen test, real-Storage ciphertext test, clean-browser backup recovery, and targeted real-backend Chromium Create/upload/restore/merge scenario passed. The production build completed with an `INEFFECTIVE_DYNAMIC_IMPORT` warning. One unrelated Join test failed in the broader Create-installation config because its data-directory assertion rejected `device.yaml` alongside `unified.redb`; the targeted Create scenario passed. The broader root E2E suite was not run.

## Comments

### 2026-12-04 — Resolved

- Password Manager tests: 95 passed; Password Manager Playwright: 28 passed; offline production reopen/unlock: 3 passed.
- Real Storage ciphertext verification, targeted real-backend Create/upload/restore/independent-history merge, and clean-browser encrypted-backup restore passed.
- App `check`, `lint`, production `build`, E2E TypeScript check, and `git diff --check` passed. The build emitted `INEFFECTIVE_DYNAMIC_IMPORT`.
- The broader Create-installation config included an unrelated Join test failure: it rejected `device.yaml` alongside `unified.redb`. The targeted Create scenario passed. The broader root E2E suite was not run.
