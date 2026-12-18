# 07: Narrow Management permission evaluation dependencies

**What to build:** Remote Management permission evaluation depends on a narrow token-issuer capability instead of the complete IdP HTTP router state. The existing typed permission request still produces one audited boolean decision.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Introduce the token-issuer port at the remote-owned service seam, provide production and test adapters, update the Management permission client and composition, and remove the router-state dependency.

**Non-goals:** Do not change permission actions, targets, policy namespaces, actor binding, token scopes, or Management's CRUD contracts.

**Current evidence or qualification limits:** The current remote adapter takes complete router state only to issue and validate its service token. Existing local and remote permission tests establish the expected decision and audit behavior.

- [ ] Permission evaluation no longer accepts or depends on complete HTTP router state.
- [ ] Production token issuance and test substitution satisfy the same narrow token-issuer port.
- [ ] The generated-client conversion, response audit check, and typed request-to-boolean behavior remain unchanged.
- [ ] Invalid caller, actor, scope, target, and upstream failures retain their current denial behavior.
- [ ] Focused IdP and Management permission-client tests pass through the narrowed interface.
