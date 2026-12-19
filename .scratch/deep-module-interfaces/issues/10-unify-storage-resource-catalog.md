# 10: Unify Storage Resource catalog contracts

**What to build:** Storage exposes one predictable catalog interface for every Resource kind. Ordinary creation uses collection POST, idempotent ensure uses PUT, and handwritten clients expose one method and result shape for each goal.

**Blocked by:** None (can start immediately).

**Status:** needs-info

**Work status:** catalog alignment delivered; KV ensure blocked on identity semantics

**Scope:** Align SQL, KV, and filesystem create and ensure routes, remove duplicate SQL listing and the older parallel filesystem handle family, regenerate OpenAPI clients, update callers, and delete obsolete contract documentation.

**Non-goals:** Do not unify SQL, KV, and filesystem persistence or queries, change creation-key and name identity rules, or retain legacy routes and aliases.

**Qualification scope:** Storage catalog HTTP operations and their Rust and TypeScript clients. This change does not qualify SQL synchronization or change persisted data or the synchronization wire protocols.

- [x] SQL, KV, and filesystem ordinary creation all use POST on their collection routes.
- [x] SQL and filesystem idempotent ensure operations both use PUT while retaining their distinct identity and conflict rules.
- [x] Duplicate SQL listing methods and the older filesystem handle family are deleted without aliases.
- [x] Common summary and detail schemas are shared only where fields and semantics are identical.
- [x] OpenAPI export, client generation, generated SDK builds, and affected Rust and TypeScript callers succeed.
- [x] Storage catalog authorization, sharing, and error behavior remain covered by focused contract tests.
- [ ] Resolve whether KV needs an ensure operation and, if so, define its identity, namespace, and conflict rules before adding `PUT`.

## Comments

- The spec calls for `PUT` ensure on every Resource kind. Ticket 10's original acceptance checks name only existing SQL and filesystem ensure operations. KV `POST /kv` provisions an independent Resource with a generated ID and optional display name; the current contract has no KV ensure identity. Do not treat the display name as an identity or copy SQL creation-key semantics without a decision. The KV contract remains unchanged.
