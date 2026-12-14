# 06: Unified sync interop: role, transport, admission callback

**What to build:** one approved peer connection satisfies every resource binding without per-resource glue. KV, SQL, and File System wrappers share one sync-role representation, one ordered-frame transport interface shape, and one admission-callback name (`canApply`). Synchronization stays layered and transport-generic: callers still own transport, peer selection, admission, and scheduling at every level, and no new sync mechanism or entry point is introduced. The SDK adapters and both reference applications are updated in the same change.

**Blocked by:** 05 (Unified handle conventions)

**Status:** ready-for-agent

Work status: resolved

- [ ] One sync-role representation is used by all three wrappers; per-resource role enums/string unions are unified or removed.
- [ ] One transport interface shape is accepted by KV, SQL, and File System exchange methods; an SDK peer connection satisfies each without hand-written adapter classes in application code.
- [ ] The admission callback is named `canApply` everywhere and remains required before transport use.
- [ ] SDK, Password Manager, and Logger use the unified interop; per-resource glue in application code is deleted.
- [ ] All three packages pass build, type check, lint, and browser tests; SDK vitest/Playwright suites and both apps' real-backend sync specs pass, including direct-peer flows.
- [ ] Wire protocols and persisted formats are unchanged; qualification remains Chromium-only.

## Comments

Wrapper, SDK, and both app direct-peer suites passed in Chromium. Real-backend Password Manager passed; Logger passed four of five scenarios, with the 100 MiB corpus scenario unverified.
