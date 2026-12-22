# Qualify vault sync on a Sync Server and a second Installation Device

Status: ready-for-agent

Work status: Resolved

Milestones: [M2 — Single-Node encrypted synchronization](../../docs/goal.md#m2--single-node-encrypted-synchronization), [M3 — Two-Device offline use and administration](../../docs/goal.md#m3--two-device-offline-use-and-administration).

## Problem Statement

I can use Password Manager without an account, then sign in to my Sync Server to restore the vault in a clean browser profile. But this does not tell me whether the same workflow survives a restart of a Node created through normal setup. It also does not let me put a usable native Replica on a second Installation Device. Approval admits the Device, and Selection records where I want my Resource, but neither tells me whether I can open the vault there without the original Node. Direct browser sync is a different workflow.

## Solution

First, qualify the existing signed-in web workflow against a fresh production Unified Node and through a cold restart. Run that check in CI. Then make a second Node join that Installation as a Device, without adding a server authority. Start its native Storage replication and use the selected vault on that Device. Verify that offline edits converge and that learned revocation stops later replication without erasing the local copy.

## User Stories

1. As a vault User, I want to create, edit, lock, and unlock a vault without signing in, so that network loss does not stop local work.
2. As a vault User, I want to sign in to my Sync Server and synchronize automatically, so that I do not have to move files or start each exchange.
3. As a vault User, I want my vault master password and item contents to stay out of server plaintext, so that the Sync Server can store vault history without reading those values.
4. As a vault User, I want to restore the vault in a clean browser profile and unlock it with its existing password, so that I can recover without the original browser.
5. As a Sync Server operator, I want a restart with the same data root to retain the Installation and vault history, so that routine maintenance does not require setup or upload again.
6. As a vault User, I want sign-out to stop Storage exchange without deleting my local vault, so that local use remains possible.
7. As an Installation administrator, I want to approve a second Device from the existing Installation, so that I do not configure a second identity or policy authority.
8. As a Resource owner, I want placement to apply only to the selected vault, so that Device approval does not copy other Users’ or Applications’ data.
9. As a vault User, I want to open the vault from the receiving Device’s native Replica, so that I can use it when the original Node is unavailable.
10. As a vault User, I want to edit on both Devices while disconnected, so that both Devices retain my work and converge when they reconnect.
11. As a vault User, I want the receiving Device to restart from retained state without repeating Join, so that I can still use the retained vault when the original Node is unavailable.
12. As an administrator, I want Selection and Replica readiness to be distinct, so that I do not mistake desired placement for a usable copy.
13. As an administrator, I want deselection to stop later replication of that Resource, so that I can change placement without deleting the Resource or revoking the whole Device.
14. As an administrator, I want learned Device revocation to stop later native exchanges in both directions, so that a revoked Device no longer participates in replication.
15. As a vault User, I want revocation to leave copies already delivered alone, so that I do not mistake revocation for remote erasure.
16. As a vault User, I want to distinguish Sync Server, Direct browser sync, and Installation Devices, so that I know which setup and recovery steps apply.
17. As an application developer, I want to keep using the public SDK and persistence interfaces, so that the native path does not require new vault identity or reconciliation logic in the app.
18. As a maintainer, I want the production web and native workflows checked from a clean checkout in CI, so that a seeded fixture or a passing unit suite cannot hide a broken handoff.
19. As a contributor, I want pull request checks to run without registry write access, so that I can get feedback from a fork.

## Implementation Decisions

- Deliver the web sync check first. The native check depends on that working production Create path and actual Password Manager SQL Resource. Use one Installation, one User, one Application, and one vault for the main workflow.
- Keep IdP identity, Management permissions, Device approval, and Storage access and Selection separate. A Resource stays in its `(owner subject, Application)` namespace. Native exchange requires approved Devices and exact Selection for both endpoints. OIDC sign-in, Resource Grants, and Room membership do not substitute for that placement check.
- Make production Unified Create and Join agree on verifiable Installation information. Keep the protected pairing and approval flow. A joined Node starts the authorized local Storage replication runtime from retained Device state; it does not start a new IdP or Management authority. Do not add fixture routes or bypass approval to make Join work.
- Use the existing Storage and application interfaces for the receiving Device’s Replica wherever possible. Password Manager keeps its vault format, encryption, validation, and consent. The SDK coordinates exchange; SQL owns history and reconciliation. Do not add a separate sync algorithm, identity model, or transport protocol to the app.
- Keep **Sync Server**, **Direct browser sync**, and **Installation Devices** distinct in affected UI copy and current-support docs. Show Selection as desired placement. Do not report Replica readiness unless Storage can confirm it. Do not add a new readiness API for this spec.
- Use one pnpm version across the workspace and CI. Do not make untrusted pull request checks depend on publishing a CI image. Run the acceptance checks with fresh or correctly invalidated build artifacts and independent data roots.
- Preserve the vault format, retained data, and wire protocols. If setup needs a public contract change, update that contract in place and regenerate OpenAPI and clients where applicable. Do not add compatibility routes, migrations, or parallel implementations.

## Testing Decisions

1. **Web application and production Sync Server.** Extend the existing real-backend Chromium vault scenario. Use normal Management Create without seed data. Create and edit the vault while signed out. Sign in and verify automatic upload. Check the authorized Storage view and isolated server persistence for the absence of the test master password and item plaintext; vault names are not secret under the current contract. Restart the production process with the same root and public addresses, sign in from a fresh profile, and unlock the restored vault with the original password. Verify that a later edit syncs and sign-out stops further exchange without deleting local data. Make the scenario a CI check on pull requests and the main branch.
2. **Production two-Node workflow.** Start two production Nodes with fresh roots. Create on A, request Join from B, and approve B through the public setup and Device flow. Use the public Storage contract to select the actual vault Resource. Verify that B receives a usable native Replica, then open it with Password Manager through the supported local path. A browser restore from A, Room pairing, attaching a database, or seeing Selection does not count. While the Devices are disconnected, edit distinct vault items on each. Verify use of the retained Replica after a cold restart of B with A unavailable. Reconnect and check that both Devices show both edits. Verify deselection stops later replication without deleting the Resource. With Selection restored, revoke B and, after B learns the revocation, verify that later changes do not cross in either direction and its existing local copy still opens. Run the scenario in CI on the named supported test platform.
3. **Reuse narrower tests for failure detail.** The existing native SQL offline convergence and Selection tests, protected Join tests, and generated-contract checks cover the smaller interfaces. Extend them only where needed to isolate failures. Do not replace the two public workflows with mocks, direct storage writes, or seeded success. Use visible state or API results to verify outcomes, not internal call counts or fixed delays.

## Out of Scope

- Production password-manager qualification, broader autofill behavior, and further Bitwarden interoperability work.
- Changes to shared-vault grants or their existing browser flow. Sharing remains a separate north-star outcome, not a substitute for Device placement.
- Direct Room, signaling, WAN, or browser coverage expansion. Independent server and desktop deployment qualification.
- M4 filesystem Residency and FUSE, expanded KV and mesh support, and package publishing. General CI or build-cache redesign beyond what these checks need.
- New sign-in while offline, immediate global revocation, and remote erasure.

## Further Notes

The [web vault scenario](../../apps/password-manager/tests/sync.spec.ts) checks encrypted browser restore after a production Node restart and offline history merge without Selection. The [Unified restart scenario](../../services/unified-server/tests/composition.rs) uses seeded state. The [native Storage scenario](../../services/storage-server/tests/storage_replication_selection.rs) demonstrates SQL convergence with fixture policy and pre-provisioned Resources. These are useful starting points, not qualification for the missing public workflow. Update current-support claims only after the matching checks pass.

## Comments

Implementation tickets 01–05 are integrated on `vault-sync-qualification`. Resolution records completed implementation, not full CI qualification.

Local evidence includes recorded Chromium passes for browser restore, native Replica open, cold restart and convergence, and deselection and learned revocation. The browser restore and restart pass records are later than the final implementation commit; the revocation pass and combined native pass are from earlier runs. A prior native run failed the first-open case, so these records do not establish a clean full-suite pass on the final tip. The production SQL transfer process check also passed locally with existing build outputs; it checks protected Join, retained approval, exact placement, and deselection, not the full browser workflow.

Earlier ticket logs also record 29 passing Unified composition tests, 46 Storage client tests, and 94 SDK tests with 2 skipped. These are focused results, not a general CI pass on the integration tip.

The Ubuntu Chromium job is configured for pull requests targeting `main` and pushes to `main`. CI builds its local image without registry publishing for fork checks. GitHub returned no CI runs for this integration branch at closeout. Hosted acceptance and fork execution remain unverified. The local records do not establish a clean-checkout build or a full general CI pass (curated Rust tests, Clippy, CRAP, frontend checks, generated contracts, or image builds).
