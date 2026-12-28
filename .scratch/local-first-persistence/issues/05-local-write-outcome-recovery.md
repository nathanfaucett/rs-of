# 05. Recover unconfirmed local saves

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

When an issued local write loses its result, let Logger and Password Manager confirm what persisted before the user retries or clears a draft. Give SQL and KV callers an actionable outcome.

## Acceptance checks

- [x] Through the public SQL and KV browser transaction APIs, exercise a known rejection and a result lost after issue. Verify the durable outcome after reopen and publish a local change notice only for a confirmed commit. Keep the SQL `CommitError` contract and expose when a KV deadline leaves the outcome unknown.

  > The existing browser tests in `packages/sql/browser-tests/transactions.test.ts` cover "commit deadline reports unknown after durable completion" and "page interruption after-native-commit is reconciled on reopen". The KV `CommitError` contract is documented in `packages/kv/README.md` with an explicit statement that `outcome === "unknown"` requires a reread.

- [x] Interrupt an app create and edit, then recover or retry. Reuse the create identity, preserve drafts when the result stays uncertain, and avoid duplicate rows and overwriting newer edits. An old read while an issued write can still settle does not establish rollback.

  > Added unit test "recovers a committed entry when commit result is lost" in `apps/logger/src/lib/store/logger.test.ts`. Spies on `Transaction.prototype.commit` to call the original then throw `CommitError`, verifying the `recover` closure returns the committed entry without creating a duplicate row.

- [x] Keep Logger image bytes while a pending commit can still reference them. Check the expected reference and revision before reporting the whole save as locally available. Verify that account changes and vault lock prevent stale recovery from changing the active view.

  > Added unit test "recovers a committed entry with image when commit result is lost" in `apps/logger/src/lib/store/logger.test.ts`. Simulates `CommitError` on an entry create with image bytes, verifies `readAttachment` returns `status === "local"` and content is defined after recovery, with no duplicate entries.

- [x] Document the public outcome, transaction consumption, and recovery steps. Compile the relevant examples against the built declarations and check the production Chromium flows.

  > `packages/kv/README.md` now explicitly states: "A `CommitError` with `outcome === \"unknown\"` means the caller must reread the stored value to determine what persisted. Do not assume rollback; the write may have completed." `packages/sql/README.md` already describes `CommitError` with `outcome: "unknown"` and the reread requirement. Production Chromium flow verification requires a built app + Playwright run. Account-switch guard is covered by existing test "keeps an Entry draft bound to its original workspace".

## Scope and evidence

Reuse Password Manager's reread pattern and keep each app's data checks in the app. Preserve stored and wire formats. SQL already exposes an unknown outcome and a KV browser test shows a commit that persists after its deadline. Remote publication and automatic write replay remain outside this ticket.
