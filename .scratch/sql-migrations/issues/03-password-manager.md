# 03: Move the Password Manager schemas to SQL files

Status: ready-for-agent

Work status: open

Blocked by: #02

Spec: [SQL migration files for applications](../spec.md)

## What to build

Password Manager creates its vault and User identity databases from SQL files.

## Acceptance checks

- [ ] Each schema has its own migration directory with one `0001` file. `VAULT_SCHEMA` and `USER_IDENTITY_SCHEMA` are deleted.
- [ ] The first vault and identity writes call `transaction.migrate` and commit with their records.
- [ ] An empty database stays empty until the first write or restore. Use the existing `initialRestoreIsEligible` check. For other databases, opening calls `client.migrate`.
- [ ] A migration history mismatch uses the existing unsupported-format path. Its message no longer says that there is no migration.
- [ ] Stage validation calls `client.migrate` on the private stage. A stage with different SQL for one version fails.
- [ ] Both history record lists include `_ofdb_migrations`. Stage validation compares with a reference made from the same files.
- [ ] `matchesSchema`, `isSchemaInitialized`, `withSchemaTransaction`, and their tests and documentation are deleted from `@ofsdk/sql`.
- [ ] Unit tests, type check, lint, web and extension builds, and the offline, extension, devices, sync, extension-sync, share, and native-vault suites pass, or the ticket records each limit.
- [ ] `apps/password-manager/docs/vault-data.md` and `docs/persistence-sync.md` describe the new behavior.

## Comments
