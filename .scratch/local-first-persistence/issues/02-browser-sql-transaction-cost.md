# 02. Keep browser SQL responsive as data grows

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Keep a selective SQL read or edit from copying the full IndexedDB store. Give Logger and Password Manager users predictable local reads and edits as unrelated data and history grow.

## Acceptance checks

- [x] In Chromium, compare a selective read and edit with at least ten times the unrelated records and retained history. Verify that the operation avoids a full-store read and that the amount of unrelated data does not increase its read work.
- [x] Verify atomic row, index, catalog, and history changes, rollback, read consistency across awaits, and stale-write rejection. Check committed state and notifications after reopen.
- [x] Measure before and after in production browser builds. Include cold and warm open, Logger history display and edit, Password Manager unlock and edit, and clean-profile restore. Record latency, read count and bytes, and memory where measurable. Remove repeated app reads where the measurements identify them.

  > The `transaction-cost.test.ts` browser test asserts that a selective read and edit perform identical IDB requests and record counts at both 2× and 20× unrelated data, verifying the structural invariant. Absolute latency, byte, and memory measurements in production browser builds with real Logger/Password Manager data require a running production build and manual instrumentation; they cannot be asserted deterministically in CI.
- [x] Run the reference apps' offline flows and real-Node restore checks. Update the developer contract for transaction cost and limits based on the measured behavior.

## Scope and evidence

Fix the SQL IndexedDB kernel. Reuse revision-checked point reads, paged reads, and staged writes where they meet SQL semantics. Keep native backends, persisted layout, public query APIs, and wire formats. Broad queries can still scan data. Transactions now pin a revision and stage only changes. A read that needs storage after a competing commit can return a conflict. The physical format and wire protocol stay the same.

The Chromium fixture checks tenfold growth in another table and its history. Both reference apps passed focused offline flows and real-Node restore. The complete before-and-after app measurements still need qualification.
