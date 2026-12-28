# 03. Sync larger SQL histories

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Let established SQL Replicas exchange a manifest that exceeds one frame. Preserve the frame and cumulative receive limits and keep local data usable when an exchange still exceeds a supported limit.

## Acceptance checks

- [ ] Sync small rows and Tombstones from a fixture whose old manifest exceeded 1 MiB but whose new exchange fits the session budget. Verify convergence, frame size, and selected discovery for unchanged and single-edit rounds.
- [ ] Interrupt a manifest and retry. Reject malformed ordering, oversized frames, and cumulative over-budget input before applying work from incomplete negotiation. Preserve earlier committed batches after a later failure and keep private restore and publication receipts correct.
- [ ] Exercise the affected public browser, real-Node Storage, and native paths. Check that a limit error leaves local reads and writes usable.
- [ ] If framing changes the wire format, bump the SQL history version and update WASM, native, direct, and Storage consumers together. Align published declarations, fixtures, and documentation. Verify explicit rejection of an earlier version and preservation of persisted history.

## Scope and evidence

SQL history owns the change. Reuse bounded framing patterns. Preserve per-row and total budgets, authorization checks, and persisted formats. The current broad exchange sends one complete manifest frame. Existing native capacity fixtures provide a baseline and do not qualify browser capacity.
