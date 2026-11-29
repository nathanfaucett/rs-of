# Remove repository-internal legacy compatibility glue

Status: ready-for-agent

## Problem Statement

The repository contains parallel old and current behavior. Some readers accept old persisted shapes, some setup paths upgrade retained records, and some public APIs expose legacy protocols beside their replacements. Positive tests and documentation preserve these paths.

This makes the current contract unclear. It also allows old state to keep working through glue instead of requiring one explicit current contract. The user requires no repository-internal legacy support, migrations, compatibility shims, or multi-version behavior.

## Solution

Remove the confirmed legacy branches and parallel surfaces. Each context exposes one current contract and one current persisted representation.

Old or unsupported state must fail closed without modification. No code may migrate it, infer its mode, regenerate credentials, or silently add new grants or audiences. Users must create a fresh data root when retained state does not match the current contract.

Deliver the cleanup in independent phases:

1. Remove small isolated compatibility branches and dead artifacts.
2. Remove setup, reset, internal schema, and vault upgrade paths.
3. Remove legacy synchronization protocols and duplicate generated Storage contracts.
4. Validate every affected owner through its public contract and regenerate public clients where required.

Do not add replacement adapters. Delete the old path, its consumers, positive legacy tests, and obsolete guidance in the same change.

## User Stories

1. As an Installation administrator, I want initial Management provisioning to accept only the exact current administrator recipe, so that an older receipt cannot bypass current policy requirements.
2. As an Installation administrator, I want setup retries to remain idempotent for the exact current receipt, so that recovery does not issue duplicate Roles or Permissions.
3. As a Node operator, I want retained OAuth Client registrations to match the current registration exactly, so that restart does not silently change Client authority.
4. As a Node operator, I want the current Storage introspection audience provisioned from the start, so that no retained-client upgrade is necessary.
5. As a Node operator joining an Installation, I want only the current signed-pairing journal states, so that an obsolete POST flow cannot recover through a different authorization path.
6. As a Node operator, I want exact current pairing retries to remain available, so that an interrupted current Join can resume safely.
7. As a security maintainer, I want IdP setup and reset to accept only the current private-attempt inventory shape, so that version-dependent secret handling cannot occur.
8. As a security maintainer, I want unsupported secret inventory to remain untouched after rejection, so that cleanup cannot destroy evidence through an inferred old format.
9. As a filesystem maintainer, I want metadata written and read in one Blob JSON representation, so that no alternate persisted JSON representation remains accepted.
10. As an application developer, I want one SQL history synchronization contract, so that I cannot accidentally use the legacy direct-peer push protocol beside current history synchronization.
11. As an application developer, I want one KV history synchronization contract, so that old push messages cannot be applied through a parallel facade.
12. As a WASM consumer, I want compatibility aliases for removed push synchronization to disappear, so that the exposed API identifies only supported operations.
13. As a synchronization maintainer, I want current subscriptions and commit notifications to remain intact, so that removing the old wire protocol does not remove current change observation.
14. As a Password Manager user, I want vaults to use one current schema, so that opening a vault does not run an internal migration plan.
15. As a Password Manager user, I want unsupported vault state rejected without deletion, so that old data is never modified or silently upgraded.
16. As a Password Manager user, I want the obsolete migrated flag removed, so that current vault records expose only meaningful current state.
17. As a Password Manager user, I want invalid Boolean custom fields rejected during editing, so that an unchanged legacy value cannot bypass current validation.
18. As a Password Manager user, I want current encrypted backup and restore behavior preserved, so that cleanup does not weaken current data protection.
19. As an SDK consumer, I want one explicit SQL error name, so that no backward-compatible `Error` alias shadows the platform error type.
20. As a Storage API maintainer, I want one generated Storage model and client surface, so that old and new generated contracts cannot drift.
21. As a generated-client consumer, I want remaining callers moved to the current Storage owner, so that duplicate generated code can be deleted without adding another adapter.
22. As a service operator, I want fresh databases initialized with the complete current schema, so that startup does not replay internal schema upgrades on retained data.
23. As a service operator, I want a retained database with an incompatible schema rejected intact, so that startup cannot mutate unsupported state.
24. As an application developer using application-owned schemas, I want the public application-migration feature kept separate from this cleanup, so that repo-internal legacy removal does not remove a supported product capability without a decision.
25. As a repository maintainer, I want commented deprecated exports, orphan tests, stale fixtures, and obsolete continuous-sync guidance removed, so that dead contracts do not appear supported.
26. As a repository maintainer, I want positive legacy-behavior tests deleted with the old code, so that the suite cannot require compatibility to remain.
27. As a security maintainer, I want negative tests for unsupported input, so that old data and old wire messages are rejected without modification.
28. As a browser user, I want current sign-in, administration, vault, and synchronization workflows to keep working, so that cleanup removes only obsolete behavior.
29. As an API consumer, I want OpenAPI documents and generated clients updated atomically with route or model removal, so that public contracts do not advertise deleted operations.
30. As a future maintainer, I want documentation to describe only current behavior, so that parallel legacy guidance is not reintroduced.

## Implementation Decisions

- **Compatibility decision:** repository-internal migrations and compatibility readers are prohibited. Unsupported persisted data and wire input are rejected without modification. A fresh data root is required; no automatic deletion or conversion occurs.
- **Management provisioning:** remove acceptance of the previous administrator inventory. Exact current-receipt retries remain idempotent. No grant backfill or policy repair occurs.
- **Unified OAuth Client validation:** remove the retained Storage Client audience upgrade. Current registrations include the required introspection audience initially. Existing records must match exactly.
- **Join journals:** remove the obsolete requesting phase and owner-read recovery used by the old POST flow. Keep current prepared, dispatching, pending, approval, and approved transitions and exact pairing retry.
- **IdP private-attempt state:** accept one current inventory and Client-reference shape. Remove old reset deletion branches and old fixtures. Current reset verification and retained-evidence protection remain.
- **Filesystem metadata:** keep Blob JSON as the only representation. Alternate JSON values are invalid input.
- **SQL and KV synchronization:** remove direct-peer push protocol operations, their transports, WASM compatibility aliases, JavaScript exports, examples, and consumers. Keep current SQL history, KV history, subscriptions, commit notifications, and Storage synchronization.
- **Password Manager:** replace versioned vault upgrades with one current schema initializer. Remove the migrated flag and old-Boolean exemption. Reject unsupported stores and invalid current fields without changing retained data. Password Manager remains an example and is not provisioned at boot.
- **SQL errors:** use `SqlError` or `DbError` explicitly. Remove the backward-compatible `Error` alias and update consumers.
- **Storage generated contracts:** retain one current Storage model owner and one current Rust Storage API client. Move remaining consumers before deleting duplicate generation and artifacts. Use repository generators for all generated changes.
- **Internal service schema:** replace sequential migration playback with one idempotent initializer for the complete current schema. Validate retained schema compatibility without applying missing historical changes.
- **Dead artifacts:** remove orphan tests, nonexistent-path fixtures, commented deprecated exports, and obsolete guidance without introducing replacements.
- **Public contracts:** removal of public operations is an intentional breaking change. Update OpenAPI, generated Rust and TypeScript clients, call sites, and contract tests together.
- **Documentation:** delete obsolete behavior from current documentation. Do not add migration instructions or compatibility notes for removed paths.
- **Delivery order:** start with Management, unified Client validation, filesystem metadata, SQL errors, and dead artifacts. Continue with Join, IdP state, Password Manager, and internal schema initialization. Finish with legacy synchronization and generated Storage surfaces so all consumers move in one coordinated change.
- **No new abstractions:** use existing owner interfaces and current initialization paths. Do not add shims, adapters, version dispatch, or replacement glue to ease removal.

## Testing Decisions

- Test external behavior at the highest existing owner seam. Do not assert private helper names or preserve implementation-specific compatibility fixtures.
- **Management:** use the existing Management service provisioning seam. Prove exact current retries are idempotent and a previous receipt is rejected without policy changes.
- **Unified setup:** use the existing unified owner composition test and fresh-Create real-backend browser scenario. Prove current Client registration survives restart and an old registration is rejected unchanged.
- **Join:** use the existing Join journal and real-backend Join tests. Prove current exact pairing retry resumes and an obsolete journal phase is rejected without remote writes.
- **IdP setup/reset:** use the existing owner provisioner seam. Prove current reset behavior remains and unsupported inventory/reference shapes fail without deleting or regenerating secrets.
- **Filesystem:** use the existing filesystem metadata read/write seam. Prove Blob JSON round trips and alternate JSON values fail closed.
- **SQL/KV:** use existing public Rust and browser history-synchronization tests. Prove current SQL and KV history still synchronize and legacy push APIs/messages are absent or rejected. Compile affected examples and dependents to catch deleted exports.
- **Password Manager:** use existing vault unit tests and real-backend browser workflows. Prove current create/edit/reopen/backup behavior and rejection of unsupported stores and invalid Boolean fields without data modification.
- **Generated contracts:** run OpenAPI generation, generated-client checks, and real-owner Rust and TypeScript builds. Generated artifacts must match their owning contract.
- **Application dependents:** run filtered build, test, lint, and type-check commands, then build affected dependents. Browser or synchronization changes require real-backend browser tests; unit tests alone are insufficient.
- Remove positive legacy tests with their code. Keep or add focused negative tests for rejection and non-modification.
- Record existing unrelated qualification failures separately. Never claim an unrun or blocked check passed.

## Out of Scope

- Replacing the active User-owned Device model, including legacy enrollment, Device transfer, owner cleanup, and owner-bound Selection. This needs a dedicated Installation-Device contract specification.
- Removing or changing ordinary Storage Attach, positional SQL row decoding, local-policy sparse defaults, serde aliases with unclear origins, or unfinished adapters before their current-contract status is established.
- Removing the public application-supplied SQL migration framework. That is a separate product decision.
- Updating deprecated transitive dependencies unless required by a touched contract.
- Redesigning Management Roles, Permissions, Applications, or OAuth Client ownership beyond deleting confirmed compatibility behavior.
- Provisioning Password Manager or its OAuth Client during boot.
- Migrating existing Installations, vaults, databases, Clients, or protocol peers to new behavior.
- Fixing unrelated existing test failures.

## Further Notes

- This work advances the canonical-foundation milestone by removing parallel contracts and prepares later synchronization and Installation-Device work.
- The audit was static. Items with unclear origin were deliberately excluded rather than classified by name alone.
- Strict current-version checks, negative rejection tests, exact current retries, current key rotation, and current recovery behavior are not legacy glue and must remain.
- Existing qualification limits at specification time include an unrelated unified test compilation mismatch and an existing interrupted-merge failure late in the fresh-Create scenario. Implementation must record whether these remain and must not attribute them to this cleanup without evidence.
- Split implementation into focused issues by delivery phase when useful. Each issue must include owner tests and the same no-migration decision.
