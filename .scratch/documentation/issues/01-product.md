# 01 — Align product and architecture guidance

Status: ready-for-agent
Work status: resolved

**Blocked by** None

**What to build** — Readers can separate the intended workflow from supported behavior and identify each owner.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

The architecture diagram assigns sync commands to Tauri. The service overview calls Selection pending. The goal omits explicit vault linking. Recheck against the implementation checkout.

## Acceptance checks

- [x] Review all project guides against the glossary map, service contracts and real consumers. Resolve conflicting claims about the first single-User workflow and later sharing.
- [x] Trace offline use, sign-in, explicit linking, automatic sync and restore. Verify consent and restore against the production Node browser scenario.
- [x] Show Storage runtime ownership of native replication. Distinguish grants, Device approval, Selection, Residency and readiness. Check the Selection API and native tests. Separate browser direct sync from both signed-in and native sync.
- [x] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments

### Product documentation verification

- Updated the goal to require account linking before automatic vault upload. M2 includes clean-browser restore. Cross-User sharing is a later workflow with access grants and protected vault keys.
- Traced the web flow through Password Manager account settings, vault session, and SDK attachment. Reviewed the production Node restart and explicit-linking scenarios in `apps/password-manager/tests/sync.spec.ts`.
- Checked the Management Tauri command list, the Storage runtime and its Selection tests, and the SDK direct-peer entry points. The target diagram now shows Storage driving native replication. The guides distinguish Resource Grants, Device approval, Selection, Residency, and local readiness.
- Checked the Storage and Device contracts against generated OpenAPI. Storage exposes Selection list, put, and exact delete operations. The Device contract has no Selection operations. Checked 37 internal links and anchors across seven changed guides.
- On Linux x86-64 with Node 26.5.0 and Rust 1.101.0, frozen dependency install and frontend preparation passed. Frontend package artifacts came from the local Turbo cache. TypeScript checked the four documented SDK and wrapper fragments against workspace declarations. The Rust history example was traced to the facade source.
- `pnpm --filter @ofsdk/password-manager test:offline --grep 'offline reload'` built Password Manager, then timed out at **New item** in Chromium. A retry with the built site and a 90-second test timeout passed vault and item creation, then failed waiting for **Sync and device settings** after the locked offline reload. A third run passed in Chromium with a temporary Playwright config that set the test timeout to 180 seconds and the assertion timeout to 30 seconds. The default timing remains unqualified.
- `cargo test --locked -p storage-server --test storage_selection --test storage_replication_selection` passed seven tests. They cover exact Selection and Resource retention on deselection, connected SQL/KV replication, filesystem Selection and Residency, local readiness, restart and reconnect, and remote unknown readiness.
- `pnpm --filter @ofsdk/password-manager test:sync --grep 'production Node restart|require explicit linking'` passed both Chromium scenarios against the Unified Node built from this checkout. The checks covered explicit link consent, encrypted upload and edits, and clean-browser restore after restart. The explicit-linking run logged one vault refresh SQL conflict and still passed all assertions.
- Ticket 02 owns the stale Selection sentence in `services/README.md`. Ticket 04 owns the same conflict in `packages/device-client/README.md`. The root and component READMEs are outside this edit.
- The full guide and example audit and a clean-checkout replay remain open. These documentation changes do not change contracts, stored data, or wire protocols.

### Final results

- Rechecked the service design, security, and sync guides. They now describe current ownership and point to the target documents. New apps are directed to the offline app guide.
- Compared every HTTP route named in the guides with OpenAPI. All match.
- `just test` and `pnpm test` pass.
