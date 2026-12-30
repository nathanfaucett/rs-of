# 05: Move Password Manager schemas to migration files and delete the old interface

Status: ready-for-agent

Work status: open

Blocked by: #04

Spec: [SQL migration files for applications](../spec.md)

## What to build

Password Manager uses SQL files for its vault and User identity databases. A new profile can still restore a vault, because the app does not write a schema before the first vault or identity write.

## Acceptance checks

- [ ] The vault and User identity schemas each have their own migration directory and `0001` file. `VAULT_SCHEMA` and `USER_IDENTITY_SCHEMA` are deleted.
- [ ] The first vault write and first identity write use `transaction.migrate` and commit with their records. A guard or commit failure leaves the database `empty`.
- [ ] Opening, listing, or reading an `empty` database does not write to it. Clean-profile restore and direct-sync provenance still work.
- [ ] Opening a `pending` vault or identity database applies the pending versions before a read. Tests use a test-only second version. No second application version ships.
- [ ] For `newer`, the app tells the User to update and does not suggest a reset. The reset message appears only for an unsupported database.
- [ ] Vault and identity stage validation require the `current` state. Record policies contain only application tables.
- [ ] The web build and the extension worker contain both schemas. Extension tests create and reopen a vault.
- [ ] Unit tests, type check, lint, `test:offline`, `test:extension`, `test:devices`, `test:sync`, `test:extension-sync`, `test:share`, and `test:native-vault` pass, or the ticket records each limit.
- [ ] `Database.matchesSchema`, `isSchemaInitialized`, and `withSchemaTransaction`, their tests, their README text, and `packages/sql/src/schema.ts` are deleted. A repository search finds no caller.
- [ ] `apps/password-manager/docs/vault-data.md` and `docs/persistence-sync.md` describe the current behavior. They tell developers to reset old local and Storage data.

## Scope and evidence

Main call sites are `vault-format.ts`, `shared-database.ts`, `vault.ts`, `user-identity.ts`, and `sync-databases.ts`. Keep encryption, database names, unlock behavior, and consent unchanged. SQL migrations must not contain secrets and cannot encrypt data again.

## Comments
