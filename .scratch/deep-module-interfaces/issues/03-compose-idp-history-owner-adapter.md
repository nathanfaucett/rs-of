# 03: Compose IdP history through an owner adapter

**What to build:** Installation security synchronizes IdP public history through a neutral composition module and an IdP-owned history adapter. Device no longer receives a raw IdP database for this workflow.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Add the neutral Installation security entrypoint and IdP adapter, migrate the IdP security context, preserve the existing handshake and history protocol, and delete the superseded IdP path.

**Non-goals:** Do not move Management or Device history in this ticket, change public-history payloads, or add a generic persistence abstraction with only one long-term adapter.

**Current evidence or qualification limits:** The current Device security protocol owns raw IdP, Management, and policy database handles. Existing security history tests provide prior art, but broader offline convergence remains unqualified.

- [ ] IdP owns its public table, column, value, schema, and history validation behind its adapter.
- [ ] The neutral Installation security module completes an IdP exchange through that adapter.
- [ ] Device does not receive or open the IdP database for IdP history synchronization.
- [ ] Private keys, password verifiers, local enrollment state, and unreviewed values remain unexported.
- [ ] Existing IdP security handshake and wire payloads remain compatible without an adapter for old protocols.
- [ ] Focused IdP and Installation security tests pass through the new public composition seam.
