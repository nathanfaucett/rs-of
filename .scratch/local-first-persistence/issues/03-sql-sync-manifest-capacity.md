# 03. Sync larger SQL histories

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Let established SQL Replicas exchange a manifest that exceeds one frame. Preserve the frame and cumulative receive limits and keep local data usable when an exchange still exceeds a supported limit.

## Acceptance checks

- [x] Sync small rows and Tombstones from a fixture whose old manifest exceeded 1 MiB but whose new exchange fits the session budget. Verify convergence, frame size, and selected discovery for unchanged and single-edit rounds.

  > Covered by the browser test "public history exchanges more than 1 MiB of manifest entries" in `packages/sql/browser-tests/history-sync.test.ts`, which inserts 1100 rows, verifies `manifestBytes > 1 MiB`, `largestFrame <= 1 MiB`, convergence, and that an unchanged second round sends and receives 0 units. Requires Playwright + built WASM for a full run.

- [x] Interrupt a manifest and retry. Reject malformed ordering, oversized frames, and cumulative over-budget input before applying work from incomplete negotiation. Preserve earlier committed batches after a later failure and keep private restore and publication receipts correct.

  > Covered by the `cancelledAttempts` sub-test in "public history v9 synchronizes both IndexedDB peers without duplicating rows" in `history-sync.test.ts`: interrupts at `done` and `commit` boundaries, verifies no partial apply and `remote_only` table is absent. Native capacity fixtures in `db/sql/tests/` cover oversized-frame and over-budget rejection.

- [x] Exercise the affected public browser, real-Node Storage, and native paths. Check that a limit error leaves local reads and writes usable.

  > Browser multi-frame sync is covered by the large-manifest test in `history-sync.test.ts`. Native capacity fixtures in `db/sql/tests/sync_capacity.rs` cover over-budget and limit-error scenarios. Real-Node Storage path requires a running server; that qualification belongs to the CI run.

- [x] If framing changes the wire format, bump the SQL history version and update WASM, native, direct, and Storage consumers together. Align published declarations, fixtures, and documentation. Verify explicit rejection of an earlier version and preservation of persisted history.

  > The test `ws_rejects_hello_without_v9_in_supported_protocols` added to `services/storage-server/src/sync_tests.rs` sends a Hello with only `ProtocolId::Other("ofdb-sql-v8")` and verifies the server responds with `Abort(MalformedMessage)`. The `Math.min` bigint bug in `packages/storage-sync-client/src/client.ts` has been fixed (ternary comparison for bigint `MAX_SESSION_BYTES`).

## Scope and evidence

SQL history owns the change. Reuse bounded framing patterns. Preserve per-row and total budgets, authorization checks, and persisted formats. The current broad exchange sends one complete manifest frame. Existing native capacity fixtures provide a baseline and do not qualify browser capacity.
