# 03: Resource-scoped cleanup and retirement fencing

**What to build:** SQL staging is cleaned and recovered only by its owning Resource. Interrupted work cannot publish after cancellation, deselection, deletion, or reselection, and one namespace cannot affect another.

**Blocked by:** 02: Path-free SQL delivery and publication.

**Status:** ready-for-agent

- [ ] Successful SQL sessions remove their transient stages. Failure and cancellation remove them when possible; unresolved cleanup is reported without turning the session into a success or moving work elsewhere.
- [ ] Reopening an owning SQL store cleans only stale stages proven to belong to that store. It does not remove live contents, another Resource's active stage, publication receipts, or unrelated files.
- [ ] Deselection, deletion, learned revocation, and reselection fence existing staging and publication work before a canonical Resource path can be reused. An old handle or delayed attempt cannot write into the later Replica.
- [x] Interrupted first upload and compare publication recover only against their original destination and exact operation receipt. An unrelated stale stage or recovery record neither selects nor blocks the current destination.
- [ ] Two User/Application namespaces can synchronize concurrently. A failed, canceled, or restarted attempt in one does not modify, clean, or expose data belonging to the other.
- [x] Existing per-Resource authorization and execution checks remain effective at apply and publication boundaries. Writes already accepted under the current owner contract survive; later unauthorized work stops when denial is learned.
- [ ] Public SQL owner and real Storage runtime tests inject interruption before apply and publication, restart, path reuse, and concurrent namespace activity. Assertions use retained data, accepted writes, and operator-visible cleanup rather than internal implementation calls.
- [x] No generation-based live location, migration, version selector, legacy cleanup path, fallback, or compatibility handling is introduced.

Advances M2: Single-Node encrypted synchronization and M3: Two-Device offline use and administration.

## Qualification

Integration base and tip at validation: `b1b85787581cc0b8f5058b9a2646fa3d2efa4e3c` (`integration/resource-owned-sync-staging`). Fresh stores only. No HTTP, wire, receipt, or IndexedDB changes. No integration branch update.

Rust build and test commands used `CARGO_TARGET_DIR=.tmp/cargo CARGO_PROFILE_DEV_DEBUG=0` unless stated otherwise.

- Red: `cargo test --locked -p ofdb-sql --features redb,sql,native-stage --test client native_exchange_leaves_no_named_stage_and_fails_on_write_denial` failed as expected (exit 101, 1 failed): both peers exposed named stage files during exchange. Green: `cargo test --locked -p ofdb-sql --features redb,sql,native-stage --test client` passed (17 passed, 1 pre-existing ignore). Reopen preserves the retained history and unrelated file; the detached and write-denied roots do not fall back.
- `cargo test --locked -p storage-server --features sync --lib sync::tests::` passed (20). This includes first-upload interruption and retry, compare receipt and cancellation checks, learned authorization denial after an accepted apply, and a compare blocked at the writer across deselection and reselection. The replacement never receives the old candidate or receipt; the second namespace retains its data.
- `cargo test --locked -p storage-server --features sync --lib database_protocol::` passed (12); `cargo test --locked -p storage-service --lib database_runtime::` passed (20). An old handle cannot install a retirement fence on a replacement that reopens after restart.
- `cargo hack check -p ofdb-sql --lib --feature-powerset --include-features redb,sql,native-stage --exclude-no-default-features --locked` passed all 7 combinations on retry. `cargo clippy --locked -p ofdb-btree-redb -p ofdb-sql-history -p ofdb-sql -p storage-service -p storage-server --features ofdb-sql/redb,ofdb-sql/sql,ofdb-sql/native-stage,storage-server/sync --all-targets` passed with warnings. `cargo fmt --all -- --check` and `git diff --check` passed.
- With `CARGO_TARGET_DIR=.tmp/coverage CARGO_PROFILE_DEV_DEBUG=0`, `cargo llvm-cov --locked -p ofdb-sql --features redb,sql,native-stage --test client --lcov --output-path .tmp/owner.lcov` passed (17 passed, 1 ignored). `cargo crap -p ofdb-sql --lcov .tmp/owner.lcov --summary --fail-above` failed (exit 1, 23 of 174 functions above 30; 3 source files missing from this LCOV scope).
- `pnpm install --offline --frozen-lockfile --ignore-scripts`, `pnpm e2e:prepare` (on retry), `pnpm test:e2e:check`, and `cargo build --locked -p unified-server --features test-fixtures` passed. `E2E_BACKEND_BIN=./.tmp/cargo/debug/unified-server pnpm test:e2e --project=password-manager e2e/password-manager.e2e.ts` passed (4 Chromium tests).
- `E2E_BACKEND_BIN=./.tmp/cargo/debug/unified-server pnpm exec playwright test --config e2e/create.playwright.config.ts -g 'default Create retains'` failed (exit 1, 1 failed): timed out after 10 seconds waiting for `/setup/node`. The fresh Create offline, restart, and reconnect assertions were not reached.

Unchecked: abrupt process-kill/reopen was not injected; Linux uses unnamed stages and requires `O_TMPFILE`. At this validation tip, other Unix platforms could still leave a temporary name if killed between creation and unlink. Shared Redb namespace staging (not used by managed Storage Replicas) was not changed. Deletion during in-flight publication, end-to-end concurrent sync sessions in two namespaces, and the full interruption matrix remain unqualified. The namespace test overlaps one publication with another namespace's SQL write, not a second exchange. Workspace-wide powerset/CRAP and broader browser or platform checks were not run.


## Review follow-up

- [x] Linux staging uses the held parent directory after a pathname swap. A different parent containing the original file identity is rejected.
- [x] An issued Storage SQL Replica rejects a replacement Device root that contains the original subtree. Delivery can start again after restoring the original root.
- [x] Retirement refuses a live owner and preserves a replacement installed after the lock probe. A retry removes only the recorded file and keeps the retirement marker.
- [x] The test filesystem supports unnamed stages. A stage attempt on procfs fails with an `O_TMPFILE` diagnostic and no fallback.

The focused owner, history, client, and Storage service run passed (96 passed, one ignored). Storage WebSocket tests passed (20), as did all seven SQL feature combinations and formatting. Focused Clippy passed with warnings. The history crate compiled for `aarch64-apple-ios` with `native-stage`; no iOS runtime test ran. SQL client coverage tests passed (17 passed, one ignored), but CRAP failed (26 of 175 functions above 30, three source files missing from the LCOV scope).

Dedicated SQL file staging is now unsupported outside Linux; non-Unix Storage roots fail closed. No persisted data or wire change. Process kill, full cross-platform runtime tests, and the remaining interruption and namespace matrix were not tested in this follow-up.
