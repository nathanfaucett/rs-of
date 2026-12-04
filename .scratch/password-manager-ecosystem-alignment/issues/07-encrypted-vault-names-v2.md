# 07: Protect vault names in the v2 format

Status: ready-for-agent

Work status: open

Parent: [M2 spec](../spec.md)

**What to build:** A vault user can restore and unlock the new vault format without exposing its name to Storage. Use one app-owned definition for SQL schema, history record rules, row parsing, and database validation. Store the name in the authenticated encrypted envelope and use a non-secret selector label before unlock. Keep core secret and folder CRUD; remove the `card`, `identity`, and `sshKey` kinds from the new format.

**Blocked by:** [04: Attach by one database name and report errors at SDK setup](04-named-attachment-and-sdk-status.md). It makes the open Database name the single input to local storage and remote lookup.

## Acceptance checks

- [ ] `password-manager-v2` selects a new local store and exact Storage key. Do not read, overwrite, delete, or migrate existing `v1` data or Resources automatically. Document that the new store starts empty, how to reopen `v1` with the prior app, and how to reset development fixtures explicitly.
- [ ] Real-backend Chromium tests read remote rows through Storage and prove that vault names, secret values, and the master password are absent from readable data. Verify first upload, fresh-browser restore with the existing password, and independent-history merge for the new format.
- [ ] The generated schema, record rules, parsers, and validation agree. Invalid staged history fails without replacing current data. No decrypted name appears before unlock or in the Resource Catalog.
- [ ] Current-format encrypted backups restore in a clean browser without an account. Unsupported older schema payloads fail with clear guidance. Resolve the remaining skipped folder and backup tests: enable or replace tests for retained behavior, and remove only coverage made obsolete by this change.
- [ ] Update app docs and fixtures. Run app tests, real-backend checks, and affected workspace checks. Do not change the Storage HTTP interface or the SQL wire protocol.

## Qualification limits

The current schema stores vault names in plaintext. The new format and recovery behavior have not been tested.
