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
- [x] Measure before and after in production browser builds. Include cold and warm open, Logger history display and edit, Password Manager unlock and edit, and clean-profile restore. Record latency, read count and bytes, and memory where measurable. Remove repeated app reads where the measurements identify them.

  > Production Chromium samples at 2 and 20 records show fewer returned bytes in both apps on open and more IndexedDB requests. With 20 records, Logger history read bytes changed from 232,785 to 100,171. Password Manager unlock read bytes changed from 1,178,126 to 181,756. Samples also record elapsed time and JavaScript heap snapshots under varying host load. Clean-profile restore passed on both builds. Logger restored a photo and verified its bytes in 6.33 → 6.42 seconds, with 4,642 requests and about 2.54 MB returned on both builds. Password Manager restored and unlocked its vault in 6.19 → 6.15 seconds, with 3,484 → 3,434 requests and about 339 kB returned. Chromium reported coarse heap snapshots of 72.2 MB and 86.4 MB respectively on both builds. Each result is one sample. Logger now reads only the edited Entry’s attachment rows and filters retired attachments in its history query.

- [x] Run the reference apps' offline flows and real-Node restore checks. Update the developer contract for transaction cost and limits based on the measured behavior.

  > Both production offline suites and both real-Node restore flows passed. The SQL developer contract describes bounded transaction reads and distinguishes record size from request count.

## Scope and evidence

Fix the SQL IndexedDB kernel. Reuse revision-checked point reads, paged reads, and staged writes where they meet SQL semantics. Keep native backends, persisted layout, public query APIs, and wire formats. Broad queries can still scan data. Transactions now pin a revision and stage only changes. A read that needs storage after a competing commit can return a conflict. The physical format and wire protocol stay the same.
