# 06: Hide IdP implementation behind explicit owner operations

**What to build:** IdP callers use explicit OAuth, identity administration, provisioning, and signer operations. They can no longer read or mutate service repositories, key stores, or OAuth configuration directly.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Make OAuth service dependencies private, replace direct provisioning access with owner operations, update all callers and tests, and remove obsolete repository re-exports and public field access.

**Non-goals:** Do not change OAuth/OIDC wire behavior, credential formats, issuer rules, setup recovery semantics, or key custody. Do not create one shallow public trait per repository.

**Current evidence or qualification limits:** Static review found direct provisioning access to Client repositories, key repositories, private keys, and OAuth configuration. Existing OAuth, Node provisioning, restart, and recovery tests provide behavior coverage.

- [ ] OAuth service repositories, key service, and OAuth configuration are private implementation details.
- [ ] Provisioning and signer workflows call explicit owner operations instead of repository or private-key access.
- [ ] Setup creation, retry, recovery, issuer validation, key rotation, and signer verification retain current behavior.
- [ ] Former public dependency re-exports and direct field callers are removed without compatibility shims.
- [ ] Focused IdP service, IdP server, and Node provisioning tests pass through public interfaces.
- [ ] Rustdoc presents caller-goal operations rather than persistence details.
