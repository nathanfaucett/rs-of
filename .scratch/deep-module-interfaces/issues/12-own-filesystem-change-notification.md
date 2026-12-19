# 12: Make filesystem attachment own local change notification

**What to build:** Browser filesystem attachments synchronize after ordinary local writes without application-managed wake calls. High-level Storage and direct-peer attachment share SQL's attach/detach model, and Logger no longer forwards SQL commits to filesystem sync.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Expose browser metadata-change notification, subscribe inside high-level filesystem attachment, remove manual wake wiring from affected applications, and preserve initial exchange, browser wakeups, detach, and local-data retention.

**Non-goals:** Do not add durable replay, remote deletion, new Residency behavior, new direct-peer approval rules, or a new filesystem synchronization protocol.

**Current evidence or qualification limits:** The browser wrapper uses the native metadata notification. Storage and direct-peer attachments subscribe to it; Logger does not forward SQL commits. No HTTP, wire, or persisted format changed.

- [x] Browser metadata notification is coalesced, is not durable replay, and requires reconciliation after lag.
- [x] High-level filesystem attachment performs its initial exchange and subscribes to local changes internally.
- [x] A local filesystem write triggers Storage and affected direct-peer synchronization without a caller-supplied manual wake.
- [x] Logger's SQL-to-filesystem wake forwarding is removed while attachment records and content still converge in supported scenarios.
- [x] Detach unsubscribes, rejects new work, waits for admitted work, and preserves local content on cancellation, failure, and sign-out.
- [x] Focused filesystem, SDK browser, Logger, and real-backend synchronization tests pass after dependency rebuilds.

## Validation

- Rust: `cargo test --locked -p file-system --all-targets` (96 passed), focused Clippy, and workspace rustfmt check passed. The Unified and signaling servers built.
- After rebuilding the filesystem WASM and TypeScript wrapper and the SDK, the filesystem Chromium suite passed 11 tests. SDK tests passed 184 Vitest cases (4 skipped) and 29 Chromium cases. Concurrent SDK browser runs showed intermittent peer failures; a standalone complete run passed.
- Filesystem, SDK, and Logger lint and type checks passed. Logger passed 89 Vitest cases and all 12 direct-device Chromium tests against the production build and local signaling server.
- All six real-Node Logger Chromium scenarios passed across split runs. The initial run timed out during the 100 MiB corpus, which passed separately. Stale Logger test selectors were updated to match the current UI. The Storage integrity test writes after the initial exchange and verifies the bytes on the server without a manual wake. The photo test checks Storage can read image bytes before closing the source browser.

Qualification is limited to these local Chromium and native filesystem checks. Other browsers, WAN operation, broader native multi-Device synchronization, and workspace-wide Rust tests and CRAP checks were not run.
