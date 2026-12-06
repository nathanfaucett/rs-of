# 02: Complete owner contracts and fresh administrator policy

**What to build:** Application developers consume complete generated owner contracts instead of maintaining UI copies of server responses. Define all untyped IdP owner responses used by the applications, regenerate Rust and TypeScript clients, and remove manual response wire schemas from the management application. Fresh Installation setup grants the complete current administrator Permission set, including Storage catalog administration. Delete the one-time Storage-catalog policy upgrade operation, service behavior, and UI. No compatibility or policy migration path is retained.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [x] IdP Application, consent, key, and other owner responses used by the applications have complete OpenAPI schemas.
- [x] Rust and TypeScript clients are regenerated from the composed owner contracts without hand-edited generated output.
- [x] The management application uses generated response types and contains no duplicate owner response wire schemas.
- [x] A fresh Installation administrator can perform authorized Storage inventory operations without an upgrade step.
- [x] Missing Storage catalog Permission still denies inventory access.
- [x] The one-time policy upgrade route, Permission migration behavior, client operation, and UI are absent.
- [ ] Generated-contract checks and affected application build, test, lint, and type checks pass.

## Comments

- Resolution: owner contracts and fresh-administrator policy are implemented.
- Passed: `pnpm openapi:export`, `pnpm openapi:idp`, `pnpm openapi:management`; IdP and Management client build/check/test/lint; app build/test/lint; `cargo fmt --all -- --check`; `git diff --check`.
- Focused Rust tests passed: IdP and Management `openapi_document_preserves_full_registered_contract_without_state`; `initial_administrator_has_every_installation_permission`; `previous_administrator_inventory_is_rejected_without_policy_changes`; `management_inventory_is_pair_scoped_paginated_and_metadata_only`.
- Limit: `pnpm --filter @ofsdk/app run check` fails with 11 `noPropertyAccessFromIndexSignature` errors in dynamic-environment accesses in four unchanged app state files. No ticket-related app type errors remain, so acceptance check 7 stays unchecked.
