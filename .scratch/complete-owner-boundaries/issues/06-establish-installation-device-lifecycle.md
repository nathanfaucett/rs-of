# 06: Establish Installation-level Device lifecycle

**What to build:** An Installation administrator manages Devices as approved Installation endpoints rather than User-owned data principals. Device enrollment, pairing approval, rename, restriction, and revocation work through Device and generated clients without an owner subject. Delete Device transfer, old-owner cleanup, Device-owned Selection, related schemas, APIs, UI, and tests. Management continues to authorize administration. After this ticket, native Resource Selection is intentionally absent until Storage-owned Selection arrives; this is an integration-stage limit, not a release claim.

**Blocked by:** 02 — Complete owner contracts and fresh administrator policy.

**Status:** ready-for-agent
**Work status:** resolved

- [x] Device records and observations contain Installation endpoint identity, approval state, configuration, and lifecycle metadata, with no User owner.
- [x] Authorized Users can enroll and approve Devices through the current endpoint-key proof contract without establishing Resource access.
- [x] Rename, restriction, listing, and revocation work through Device APIs and the management application.
- [x] Device transfer requests, transfer Permissions, old-owner cleanup, pending cleanup, owner activation, and singular owner lookup are absent.
- [x] Device-owned Selection records, routes, generated contracts, repository behavior, and UI are absent rather than merely denied.
- [x] Management Permissions remain necessary for Device administration and do not become Resource grants.
- [x] Fresh Installation setup and Device lifecycle acceptance pass through public contracts; unsupported retained Device state is refused intact.
- [x] Documentation states that native Resource Selection is pending later tickets and makes no shared-Replica qualification claim yet.

## Comments

- Resolution: Device lifecycle is Installation-scoped and retains separate Management authorization. Removed Device transfer, old-owner cleanup, singular-owner, and Device-owned Selection surfaces. Storage-owned Resource Selection remains pending.
- Verified: schema tests (3), Device lifecycle/Management tests (14), restriction tests (2), and composed OpenAPI test (1) passed. OpenAPI export and Device/Management client generation passed. Both TypeScript clients passed check, lint, and build; their test commands found no test files. App tests (60), build, and lint passed. Unified-server and owner-boundaries targets compiled. Rust formatting and `git diff --check` passed; the Svelte autofixer found no issues. Fresh public Create/reopen passed with `cargo test -p idp-unified --test owner_boundaries owner_composition_tests::create::production_independent_create_and_offline_reopen -- --ignored --nocapture` (parent and spawned child each passed); Management-authorized `GET /devices` returned the Created endpoint with no `ownerSubject`. Unsupported retained-state refusal/current reset passed with `cargo test -p idp-unified --test owner_boundaries owner_composition_tests::create::production_independent_create_unsupported_record_refusal_and_current_reset -- --ignored --nocapture` (parent and spawned child each passed).
- Contract note: Device OpenAPI has no Device owner, transfer, owner-cleanup, or Device Selection routes/schemas. Independent `/setup/owner/*` setup endpoints remain. This is contract-shape evidence, not runtime behavior evidence.
- Follow-up: the stale IdP client declarations were rebuilt, and `pnpm --filter @ofsdk/app run check` passed with 0 errors and 0 warnings. Remaining qualification limits: retained-state refusal does not prove migration; feature-powerset sweeps, `cargo crap`, and browser E2E were not run. Native Resource Selection remains pending; shared-Replica synchronization is unqualified.
