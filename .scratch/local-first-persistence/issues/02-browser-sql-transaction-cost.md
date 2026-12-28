# 02. Keep browser SQL responsive as data grows

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Keep a selective SQL read or edit from copying the full IndexedDB store. Give Logger and Password Manager users predictable local reads and edits as unrelated data and history grow.

## Acceptance checks

- [x] In Chromium, compare a selective read and edit with at least ten times the unrelated records and retained history. Verify that the operation avoids a full-store read and that the amount of unrelated data does not increase its read work.

  > The Chromium transaction-cost fixture compares tenfold unrelated record and history growth.
- [x] Verify atomic row, index, catalog, and history changes, rollback, read consistency across awaits, and stale-write rejection. Check committed state and notifications after reopen.

  > The Chromium SQL suite covers rollback, revision conflicts, reopen, and durable notifications.
- [ ] Measure before and after in production browser builds. Include cold and warm open, Logger history display and edit, Password Manager unlock and edit, and clean-profile restore. Record latency, read count and bytes, and memory where measurable. Remove repeated app reads where the measurements identify them.

  > Production Chromium samples at 2 and 20 records show fewer returned bytes in both apps on open and more IndexedDB requests. With 20 records, Logger history read bytes changed from 232,785 to 100,171. Password Manager unlock read bytes changed from 1,178,126 to 181,756. Samples also record elapsed time and JavaScript heap snapshots under varying host load. The clean-profile restore comparison and repeated app reads remain open.

- [ ] Run the reference apps' offline flows and real-Node restore checks. Update the developer contract for transaction cost and limits based on the measured behavior.

  > Both production offline suites and the Password Manager real-Node restart and restore passed. Logger restored the photo after interrupted SQL and image transfers. Its follow-up check for combined status after a foreground change still fails.

## Scope and evidence

Fix the SQL IndexedDB kernel. Reuse revision-checked point reads, paged reads, and staged writes where they meet SQL semantics. Keep native backends, persisted layout, public query APIs, and wire formats. Broad queries can still scan data. Transactions now pin a revision and stage only changes. A read that needs storage after a competing commit can return a conflict. The physical format and wire protocol stay the same.
