# 07: Disambiguate SQL and KV value type names

**What to build:** an application using SQL and KV together cannot accidentally pass a tagged lossless SQL cell where a plain JSON KV value is expected. The two value types currently exported under the same name from the two packages get distinguishable names at the package boundary, with consumers updated. Runtime value formats and the lossless codec are unchanged; this is a type-level naming change only.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [ ] SQL tagged values and KV plain JSON values have distinct exported type names.
- [ ] SDK and application imports use the disambiguated names; no same-name confusion remains in workspace consumers.
- [ ] SQL and KV packages pass build, type check, lint, and browser tests, including the tarball consumer declaration checks.
- [ ] No runtime value-format or codec behavior changes.

## Comments

SQL and KV builds, type checks, and packed browser consumers passed. No codec changes.
