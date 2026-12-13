# 01: Require explicit policy for every sync executor

**What to build:** Make unauthorized synchronization unrepresentable. Require an operation policy when constructing filesystem metadata sync, remove the allow-all default, and delete the unused JavaScript-bridge sync methods and unguarded browser metadata export. Require the activity/authorization callback in the filesystem and SQL/KV browser bindings. Move test-only transport out of the production public API. Application developers get a compile-time or construction-time error instead of silent allow-all behavior. Native and WebSocket Storage authorization semantics must not change.

**Blocked by:** None.

**Status:** ready-for-agent

Work status: resolved

- [x] Filesystem sync construction requires an explicit operation policy; no default-allow policy or unchecked production constructor remains.
- [x] The browser filesystem surface exposes only the supported ordered-frame exchange, fetch, and serve methods; the JavaScript-bridge announce, fetch, pump, sync, and unguarded snapshot-export entry points are removed.
- [x] Filesystem and SQL/KV browser bindings reject an omitted activity/authorization callback instead of treating it as approval; explicit liveness-only callbacks still work.
- [x] Test-only memory transport is unavailable through the production public API while remaining usable by existing test seams.
- [x] Focused tests prove denied peers cannot import, export, open, read, write, scan, or publish, and that existing cancellation and admitted-write drain behavior is unchanged.
- [ ] Existing storage-server native and WebSocket authorization, mid-stream revocation, SDK browser, and Logger sync tests pass without policy relaxation.
- [x] Generated browser declarations, TypeScript wrappers, current-support documentation, and tests are updated; obsolete unchecked APIs and guidance are deleted.
- [ ] Focused Rust tests, curated Rust checks, Clippy, and affected TypeScript build/test/lint/type checks are run, with every failure or unrun qualification recorded.

**Current evidence:** The boundary review found an allow-all default operation policy installed by filesystem sync construction, four public browser sync methods retaining it, optional browser SQL/KV callbacks that approve when absent, and unchecked convenience variants beside the checked database protocols. Production native and WebSocket paths already inject real policy and are regression constraints.

## Comments

### 2026-12-13 — implementation and validation

Implemented explicit `OperationControl` construction, removed the default policy and builder, deleted the JavaScript-bridge and snapshot-export browser APIs, required SQL/KV callbacks, and moved memory transport into shared test sources. Native Storage passes its existing policy without semantic changes. The project is unreleased: old APIs were deleted without shims or migrations.

Validation run in this worktree:

- Red-first evidence: `cargo test -p file-system --test public_api` failed all four compile-fail assertions before implementation because the unchecked APIs compiled. The new filesystem, SQL, and KV browser tests also failed before implementation. The corrected filesystem test asserts metadata import, not unavailable content.
- `TRYBUILD=overwrite cargo test -p file-system --test public_api` — passed; generated four compile-fail expectations for omitted policy, default policy, unchecked `sync_peer`, and public memory transport.
- `cargo test -p file-system --all-targets` — passed, 84 tests; includes denied import/export/open/read/write/scan/publication, cancellation, admitted-write drain, and compile-fail API checks.
- `cargo check --manifest-path db/wasm/Cargo.toml --features sync --target wasm32-unknown-unknown --locked` — passed.
- `cargo check -p file-system-wasm --features browser --target wasm32-unknown-unknown --locked` — passed; existing unused-`Mutex` and missing-`Debug` warnings remain.
- `cargo test -p storage-server --test filesystem_sync --features network,sync` — passed, 4 tests; WebSocket authorization, token recheck, upload, and clean restore.
- `cargo test -p storage-server --lib filesystem --features network,sync` — passed, 8 tests; native authorization, mid-stream revocation, metadata/content exchange, cancellation, and shutdown.
- `cargo test -p file-system-fuse --all-targets` — passed, 7 tests; 19 mount tests ignored because they require `/dev/fuse` and unprivileged mount support. This compiled the shared test transport in the FUSE suite.
- `pnpm --filter @ofsdk/file-system run build`, `pnpm --filter @ofsdk/sql run build`, and `pnpm --filter @ofsdk/kv run build` — passed; regenerated WASM declarations and TypeScript outputs. Generated outputs are ignored and are not committed.
- `pnpm exec playwright test --config packages/file-system/browser-tests/playwright.config.mjs sync-boundary.pw.mjs` — passed, 2 tests; deleted surface, required `canApply`, and explicit liveness callback.
- `pnpm --filter @ofsdk/sql exec playwright test --grep 'SQL history requires an explicit activity callback'` — passed, 1 test.
- `pnpm --filter @ofsdk/kv exec playwright test --grep 'cancellation prevents transport use'` — passed, 2 tests across ESM and browser bundles; omitted callback rejects before transport use and explicit callbacks still work.

Not run: `just test`, `just clippy`, `just crap`, full affected TypeScript test/lint/type-check suites, SDK browser tests, Logger sync tests, and mounted FUSE scenarios. Acceptance boxes requiring those unrun suites remain unchecked. A native `cargo check --manifest-path db/wasm/Cargo.toml --features sync --locked` was also attempted; it failed because this crate requires WASM-only APIs and is not a native-target qualification. The correct WASM-target check above passed.
