# 05. Recover unconfirmed local saves

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

When an issued local write loses its result, let Logger and Password Manager confirm what persisted before the user retries or clears a draft. Give SQL and KV callers an actionable outcome.

## Acceptance checks

- [x] Through the public SQL and KV browser transaction APIs, exercise a known rejection and a result lost after issue. Verify the durable outcome after reopen and publish a local change notice only for a confirmed commit. Keep the SQL `CommitError` contract and expose when a KV deadline leaves the outcome unknown.

  > The public SQL and KV Chromium suites passed the unknown-outcome and durable-notification cases.

- [x] Interrupt an app create and edit, then recover or retry. Reuse the create identity, preserve drafts when the result stays uncertain, and avoid duplicate rows and overwriting newer edits. An old read while an issued write can still settle does not establish rollback.

  > Both production Chromium apps recover creates and edits after losing the commit result. Logger rejects edits from a stale image draft. Password Manager retains an uncertain draft. The store fixture verifies stable create identity and duplicate prevention.

- [x] Keep Logger image bytes while a pending commit can still reference them. Check the expected reference and revision before reporting the whole save as locally available. Verify that account changes and vault lock prevent stale recovery from changing the active view.

  > Logger production Chromium checks image bytes after the lost commit result. Chromium pauses Logger’s recovery after the durable write, switches accounts, and confirms the image stays with the original account. Production Password Manager locks before the delayed result arrives, stays locked, and shows the saved edit after unlock.

- [x] Document the public outcome, transaction consumption, and recovery steps. Compile the relevant examples against the built declarations and check the production Chromium flows.

  > The KV package consumer compiles its outcome and change notification examples. The SQL handle example compiles against built declarations. Both production Chromium offline suites passed.

## Scope and evidence

Reuse Password Manager's reread pattern and keep each app's data checks in the app. Preserve stored and wire formats. SQL already exposes an unknown outcome and a KV browser test shows a commit that persists after its deadline. Remote publication and automatic write replay remain outside this ticket.
