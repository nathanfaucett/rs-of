# 02: Path-free SQL delivery and publication

**What to build:** Every high-level native SQL synchronization operation selects staging through the opened `Database`. WebSocket delivery and publication use the same owner-managed boundary, Storage's global staging directory disappears, and Password Manager continues named encrypted synchronization.

**Blocked by:** 01: Path-free native SQL history exchange.

**Status:** ready-for-agent

- [x] Read-only history delivery, revisioned pull, first-upload receive, and compare publication no longer accept caller-selected staging directories. All Storage and Device synchronization adapters stop constructing or forwarding Resource staging paths.
- [x] The global staging-directory construction, runtime fields and parameters, and first-run recognition are deleted. The affected workflows create no shared staging directory and have no alternate legacy path.
- [x] First upload still requires an unused exact destination. Compare publication still checks the original destination, expected remote revision, candidate revision, operation identity, and current authorization before commit.
- [x] Lost receipts, duplicate operations, destination changes, cancellation, and uncertain-publication resolution retain their current durable outcomes. A staging relocation neither replays nor cancels an accepted write implicitly.
- [x] Browser SQL keeps bounded memory staging. No staging or Replica path appears in HTTP, generated clients, SDK state, catalog metadata, or synchronization messages.
- [x] The real-backend Password Manager flow passes offline creation and editing, named first upload, later ciphertext updates, reconnect, restart, and restore and unlock in a fresh browser. Storage receives ciphertext, and the Application supplies no server path.
- [x] Focused SQL owner and WebSocket runtime tests cover delivery, publication, recovery, cancellation, and different Device roots. The affected Chromium checks were run; see the qualification limit below.
- [x] No migration, compatibility overload, persisted-format version, sync-wire version, alias, fallback, legacy warning, or old-directory cleanup logic is added.

Advances M2: Single-Node encrypted synchronization.

## Qualification

- Base and integration tip at implementation: `033eb2ba32a99af15ea1fdd091d38f6c9fd5ca8e`. No HTTP, wire, receipt-format, or IndexedDB contract changed. Fresh server and Replica stores only; no migration or fallback.
- Red: `cargo test --locked -p storage-server --features sync --lib ws_first_upload_publishes_history_and_refuses_replay_on_same_resource` failed before the fix (1 failed, exit 101; `Broken pipe` when the old staging location was blocked). Green: `cargo test --locked -p storage-server --features sync --lib sync::tests::` passed 19, failed 0, ignored 0.
- `cargo test --locked -p ofdb-sql --features redb,sql,native-stage --test client` passed 17, failed 0, ignored 1. It verifies cleanup after rejected upload and receipt recovery after reopening, with the publication peers in separate roots. `cargo test --locked -p device-service --features ofdb --lib security_` passed 24, failed 0, ignored 0.
- `cargo hack check -p ofdb-sql --lib --feature-powerset --include-features redb,sql,native-stage --exclude-no-default-features --locked` passed all 7 combinations. `cargo fmt --all -- --check` and `git diff --check` passed.
- Focused `cargo llvm-cov --locked -p ofdb-sql --features redb,sql,native-stage --test client --lcov --output-path .tmp/ticket02/owner.lcov` passed (17 passed, 1 ignored). `cargo crap -p ofdb-sql --lcov .tmp/ticket02/owner.lcov --summary --fail-above` failed (exit 1): 27 of 175 functions above threshold 30, with 3 source files outside the LCOV scope. This is not a workspace CRAP qualification.
- `pnpm e2e:prepare`, `pnpm test:e2e:check`, and `cargo build --locked -p unified-server --features test-fixtures` passed. With that backend, `pnpm test:e2e --project=password-manager e2e/password-manager.e2e.ts` passed all 4 Chromium tests, including first sync and fresh-browser unlock.
- `pnpm exec biome check e2e/create-installation.e2e.ts` reported a formatter error also present on the integration tip. No unrelated formatting was changed.
- With `E2E_BACKEND_BIN=./target/debug/unified-server`, `pnpm exec playwright test --config e2e/create.playwright.config.ts -g "default Create retains"` failed twice (1 failed each, exit 1). The first run stopped at backend startup because the fixture data directory was not owner-only. After the fixture set private modes, the backend started, but Password Manager timed out after 10 seconds waiting for `/setup/node`. The fresh Create offline edit, reconnect, restart, and no-global-staging browser assertions were not reached.
- `cargo clippy --locked -p ofdb-sql -p storage-server -p device-service --features ofdb-sql/redb,ofdb-sql/sql,ofdb-sql/native-stage,storage-server/sync --all-targets` passed with warnings. Workspace-wide tests and broader browser qualification were not run.

## Merge qualification

Work status: resolved. Fresh Create passed twice with the scoped socket interception fix. All four seeded Password Manager Chromium tests passed.
