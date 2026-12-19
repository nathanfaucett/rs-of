# 06: Hide IdP implementation behind explicit owner operations

**What to build:** IdP callers use explicit OAuth, identity administration, provisioning, and signer operations. They can no longer read or mutate service repositories, key stores, or OAuth configuration directly.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Make OAuth service dependencies private, replace direct provisioning access with owner operations, update all callers and tests, and remove obsolete repository re-exports and public field access.

**Non-goals:** Do not change OAuth/OIDC wire behavior, credential formats, issuer rules, setup recovery semantics, or key custody. Do not create one shallow public trait per repository.

**Current evidence or qualification limits:** Before the merge, the IdP service and server suites passed (84 and 56, including integration tests and doctests, as reported at handoff). After merging integration tip `54de4a31`, the Client secret regression, 23 Node provisioning tests, and the IdP privacy compile-fail doctest passed. One Node provisioning test that requires the real OS credential store remained ignored. Formatting and focused Clippy passed with `future_not_send` denied; the two IdP history documentation warnings remain ticket 05 scope. The combined test build that included `unified-server` timed out; its test targets passed Clippy, but its tests were not run after the merge. No OpenAPI files changed.

- [x] OAuth service repositories, key service, and OAuth configuration are private implementation details.
- [x] Provisioning and signer workflows call explicit owner operations instead of repository or private-key access.
- [x] Setup creation, retry, recovery, issuer validation, key rotation, and signer verification retain current behavior.
- [x] Former public dependency re-exports and direct field callers are removed without compatibility shims.
- [x] Focused IdP service, IdP server, and Node provisioning tests pass through public interfaces.
- [x] Rustdoc presents caller-goal operations rather than persistence details.
