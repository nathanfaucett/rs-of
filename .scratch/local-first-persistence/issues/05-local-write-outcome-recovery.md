# 05. Recover unconfirmed local saves

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

When an issued local write loses its result, let Logger and Password Manager confirm what persisted before the user retries or clears a draft. Give SQL and KV callers an actionable outcome.

## Acceptance checks

- [x] Through the public SQL and KV browser transaction APIs, exercise a known rejection and a result lost after issue. Verify the durable outcome after reopen and publish a local change notice only for a confirmed commit. Keep the SQL `CommitError` contract and expose when a KV deadline leaves the outcome unknown.

  > The public SQL and KV Chromium suites passed the unknown-outcome and durable-notification cases.

- [ ] Interrupt an app create and edit, then recover or retry. Reuse the create identity, preserve drafts when the result stays uncertain, and avoid duplicate rows and overwriting newer edits. An old read while an issued write can still settle does not establish rollback.

  > Logger production Chromium recovers an image create and edit after the commit result is lost. The focused store tests check stable create identity and duplicate prevention.

- [ ] Keep Logger image bytes while a pending commit can still reference them. Check the expected reference and revision before reporting the whole save as locally available. Verify that account changes and vault lock prevent stale recovery from changing the active view.

  > Logger production Chromium checks image bytes after the lost commit result. The account and vault-lock cases require app-level qualification.

- [ ] Document the public outcome, transaction consumption, and recovery steps. Compile the relevant examples against the built declarations and check the production Chromium flows.

  > The KV package consumer compiles the outcome and change notification examples. The complete app flows still need qualification.

## Scope and evidence

Reuse Password Manager's reread pattern and keep each app's data checks in the app. Preserve stored and wire formats. SQL already exposes an unknown outcome and a KV browser test shows a commit that persists after its deadline. Remote publication and automatic write replay remain outside this ticket.
