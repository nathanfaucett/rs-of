# 10: Unify Storage Resource catalog contracts

**What to build:** Storage exposes one predictable catalog interface for every Resource kind. Ordinary creation uses collection POST, idempotent ensure uses PUT, and handwritten clients expose one method and result shape for each goal.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** open

**Scope:** Align SQL, KV, and filesystem create and ensure routes, remove duplicate SQL listing and the older parallel filesystem handle family, regenerate OpenAPI clients, update callers, and delete obsolete contract documentation.

**Non-goals:** Do not unify SQL, KV, and filesystem persistence or queries, change creation-key and name identity rules, or retain legacy routes and aliases.

**Current evidence or qualification limits:** Current HTTP creation conventions differ by Resource kind, and duplicate handwritten client operations have split in-repo callers. Existing generated-contract and Storage client tests cover current behavior.

- [ ] SQL, KV, and filesystem ordinary creation all use POST on their collection routes.
- [ ] SQL and filesystem idempotent ensure operations both use PUT while retaining their distinct identity and conflict rules.
- [ ] Duplicate SQL listing methods and the older filesystem handle family are deleted without aliases.
- [ ] Common summary and detail schemas are shared only where fields and semantics are identical.
- [ ] OpenAPI export, client generation, generated SDK builds, and affected Rust and TypeScript callers succeed.
- [ ] Storage catalog authorization, sharing, and error behavior remain covered by focused contract tests.
