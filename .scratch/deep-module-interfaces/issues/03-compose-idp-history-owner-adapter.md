# 03: Compose IdP history through an owner adapter

**What to build:** Installation security synchronizes IdP public history through a neutral composition module and an IdP-owned history adapter. Device no longer receives a raw IdP database for this workflow.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Add the neutral Installation security entrypoint and IdP adapter, migrate the IdP security context, preserve the existing handshake and history protocol, and delete the superseded IdP path.

**Non-goals:** Do not move Management or Device history in this ticket, change public-history payloads, or add a generic persistence abstraction with only one long-term adapter.

**Current evidence or qualification limits:** The unified Installation security entrypoint uses the IdP-owned adapter. Management and Device history paths are unchanged. Local peer tests cover the v1 exchange, disclosure rejection, and learned revocation. The separate server process test is blocked by a pre-existing duplicate `Ipv4Addr` import with `test-fixtures`. Broader offline convergence remains unqualified.

- [x] IdP owns its public table, column, value, schema, and history validation behind its adapter.
- [x] The neutral Installation security module completes an IdP exchange through that adapter.
- [x] Device does not receive or open the IdP database for IdP history synchronization.
- [x] Private keys, password verifiers, local enrollment state, and unreviewed values remain unexported.
- [x] Existing IdP security handshake and wire payloads remain compatible without an adapter for old protocols.
- [x] Focused IdP and Installation security tests pass through the new public composition seam.

## Comments

No persisted data, HTTP contract, or synchronization wire format changes. No migration or compatibility shim is needed.
