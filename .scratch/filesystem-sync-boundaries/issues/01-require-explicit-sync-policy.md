# 01: Require explicit policy for every sync executor

**What to build:** Make unauthorized synchronization unrepresentable. Require an operation policy when constructing filesystem metadata sync, remove the allow-all default, and delete the unused JavaScript-bridge sync methods and unguarded browser metadata export. Require the activity/authorization callback in the filesystem and SQL/KV browser bindings. Move test-only transport out of the production public API. Application developers get a compile-time or construction-time error instead of silent allow-all behavior. Native and WebSocket Storage authorization semantics must not change.

**Blocked by:** None.

**Status:** ready-for-agent

- [ ] Filesystem sync construction requires an explicit operation policy; no default-allow policy or unchecked production constructor remains.
- [ ] The browser filesystem surface exposes only the supported ordered-frame exchange, fetch, and serve methods; the JavaScript-bridge announce, fetch, pump, sync, and unguarded snapshot-export entry points are removed.
- [ ] Filesystem and SQL/KV browser bindings reject an omitted activity/authorization callback instead of treating it as approval; explicit liveness-only callbacks still work.
- [ ] Test-only memory transport is unavailable through the production public API while remaining usable by existing test seams.
- [ ] Focused tests prove denied peers cannot import, export, open, read, write, scan, or publish, and that existing cancellation and admitted-write drain behavior is unchanged.
- [ ] Existing storage-server native and WebSocket authorization, mid-stream revocation, SDK browser, and Logger sync tests pass without policy relaxation.
- [ ] Generated browser declarations, TypeScript wrappers, current-support documentation, and tests are updated; obsolete unchecked APIs and guidance are deleted.
- [ ] Focused Rust tests, curated Rust checks, Clippy, and affected TypeScript build/test/lint/type checks are run, with every failure or unrun qualification recorded.

**Current evidence:** The boundary review found an allow-all default operation policy installed by filesystem sync construction, four public browser sync methods retaining it, optional browser SQL/KV callbacks that approve when absent, and unchecked convenience variants beside the checked database protocols. Production native and WebSocket paths already inject real policy and are regression constraints.
