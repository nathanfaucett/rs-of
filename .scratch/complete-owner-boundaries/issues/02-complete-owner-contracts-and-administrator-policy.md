# 02: Complete owner contracts and fresh administrator policy

**What to build:** Application developers consume complete generated owner contracts instead of maintaining UI copies of server responses. Define all untyped IdP owner responses used by the applications, regenerate Rust and TypeScript clients, and remove manual response wire schemas from the management application. Fresh Installation setup grants the complete current administrator Permission set, including Storage catalog administration. Delete the one-time Storage-catalog policy upgrade operation, service behavior, and UI. No compatibility or policy migration path is retained.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] IdP Application, consent, key, and other owner responses used by the applications have complete OpenAPI schemas.
- [ ] Rust and TypeScript clients are regenerated from the composed owner contracts without hand-edited generated output.
- [ ] The management application uses generated response types and contains no duplicate owner response wire schemas.
- [ ] A fresh Installation administrator can perform authorized Storage inventory operations without an upgrade step.
- [ ] Missing Storage catalog Permission still denies inventory access.
- [ ] The one-time policy upgrade route, Permission migration behavior, client operation, and UI are absent.
- [ ] Generated-contract checks and affected application build, test, lint, and type checks pass.
