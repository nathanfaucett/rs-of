# 05: Hide persistence engines behind public Database facades

**What to build:** Service and application developers use only public Database and Client behavior for persistence, hosting, queries, transactions, and synchronization. Introduce one opaque facade-owned shared-host capability for SQL, KV, and filesystem control state. Convert all service call sites in one atomic wide refactor and remove concrete Engine, kernel, codec, Redb, raw B-tree, and backend storage exposure. Each domain context initializes and validates only its own current schema. Unsupported retained state is refused intact; there is no migration or compatibility host.

**Blocked by:** 01 — Delete obsolete synchronization surfaces.

**Status:** ready-for-agent

- [ ] Public service-facing SQL and KV contracts expose no concrete engine, kernel, codec, Redb, or internal B-tree types.
- [ ] Local and shared SQL, KV, and filesystem control state work through facade-owned handles without services naming backend types.
- [ ] Service dependency graphs contain no direct internal engine, Redb, or B-tree dependencies; transitive `ofdb` implementation dependencies remain permitted.
- [ ] Positive public-API fixtures cover shared hosting, queries, explicit transactions, and synchronization.
- [ ] Negative public-API fixtures prove concrete backend types and legacy shared handles are unavailable.
- [ ] Combined all-owner schema initialization is removed; each context initializes and validates only its own schema.
- [ ] Unsupported retained formats fail before mutation and trigger no migration or compatibility fallback.
- [ ] Appropriate feature-powerset, Clippy, CRAP, and affected public-facade tests pass.
