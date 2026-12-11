# 04: Use the transport with KV and file systems

**What to build:** Let approved browser Peers use the same WebRTC transport with an existing KV database and an existing File System. Keep the two owner interfaces and protocols separate. See the [SDK spec](../spec.md).

**Blocked by:** [SDK 02 — Open a WebRTC transport between approved Peers](02-open-webrtc-transport.md).

**Status:** ready-for-agent

**Work status:** resolved

- [x] A public KV workflow reconnects after offline updates and deletes, converges without duplicates, and retains history over restart.
- [x] A public File System workflow receives metadata and can separately fetch and read the actual file bytes. Metadata completion does not imply content is local.
- [x] Real browser tests exercise both owner interfaces. Use existing bindings where possible; expose a missing owner operation in its package instead of adding another protocol.
- [x] Do not add a common store interface, rewrite native Iroh, or claim new Full/FUSE or browser-to-native support.

## Comments

- `tests/direct-peer-owners/playwright.config.mjs`: two Chromium tests passed with a real `signaling-server` process, isolated browser contexts, and rebuilt KV and filesystem WASM artifacts. KV reconciled offline writes and a tombstone after both pages reloaded, then repeated the exchange without duplicate rows. The filesystem received metadata without local bytes, denied a pull for a path the provider did not select, then pulled and read the full file on a new connection.
- Focused `file-system` and `ofdb-kv` Rust tests, the `file-system` feature powerset, owner TypeScript build/check/lint, and four KV ESM/bundled Chromium tests passed. Filesystem WASM Clippy completed with warnings in existing code. Changed Rust files passed format checks; the workspace format check reported existing drift in two `tests/owner_composition_tests` files. CRAP and broader platform qualification were not run.
