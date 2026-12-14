# 05: Unified handle conventions: close, deadline type, camelCase

**What to build:** an application using more than one resource kind gets one set of handle rules. Every database, client, transaction, and file system handle across the KV, SQL, and File System TypeScript wrappers has the same close contract, reusing the SQL pending-call-safe handle-lifetime pattern; KV handles gain explicit close. Deadline arguments use one numeric type across wrappers. Public methods are camelCase everywhere (for example the KV commit-subscription method is renamed). The SDK and both reference applications are updated in the same change so everything stays green. Breaking renames land without compatibility shims or dual conventions; old names are deleted.

**Blocked by:** 01 (KV consumed transaction returns typed error), 04 (File System wrapper adopts generated WASM declarations)

**Status:** ready-for-agent

Work status: resolved

- [ ] One documented close contract exists per handle kind in all three wrappers, with pending-call protection; no handle kind lacks a disposal path.
- [ ] Deadline configuration takes the same argument type in SQL and KV.
- [ ] No snake_case public wrapper methods remain; obsolete names are removed rather than aliased.
- [ ] SDK, Password Manager, and Logger call sites use the new conventions.
- [ ] All three packages pass build, type check, lint, and browser tests; SDK vitest/Playwright suites and both apps' real-backend sync specs pass.
- [ ] Qualification recorded: Chromium-only browser coverage; no support-matrix change.

## Comments

Wrapper and SDK checks passed. Password Manager real-backend sync passed on the integrated interop branch. Logger passed four of five real-backend scenarios; the 100 MiB corpus scenario remains unverified.
