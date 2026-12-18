# 07: Narrow Management permission evaluation dependencies

**What to build:** Remote Management permission evaluation depends on a narrow token-issuer capability instead of the complete IdP HTTP router state. The existing typed permission request still produces one audited boolean decision.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Introduce the token-issuer port at the remote-owned service seam, provide production and test adapters, update the Management permission client and composition, and remove the router-state dependency.

**Non-goals:** Do not change permission actions, targets, policy namespaces, actor binding, token scopes, or Management's CRUD contracts.

**Current evidence or qualification limits:** The current remote adapter takes complete router state only to issue and validate its service token. Existing local and remote permission tests establish the expected decision and audit behavior.

- [x] Permission evaluation no longer accepts or depends on complete HTTP router state.
- [x] Production token issuance and test substitution satisfy the same narrow token-issuer port.
- [x] The generated-client conversion, response audit check, and typed request-to-boolean behavior remain unchanged.
- [x] Invalid caller, actor, scope, target, and upstream failures retain their current denial behavior.
- [x] Focused IdP and Management permission-client tests pass through the narrowed interface.

## Comments

The Rust permission client now takes a narrow token issuer and evaluates typed requests without router state. The production issuer retains client authentication and audience, scope, and subject validation. HTTP, OAuth, persisted data, and sync wire contracts are unchanged. Focused tests cover the injected issuer, real HTTPS evaluator, and Management permission boundaries. This change preserves authorization behavior for [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration); it does not extend workflow qualification.
