# 04: Use the transport with KV and file systems

**What to build:** Let approved browser Peers use the same WebRTC transport with an existing KV database and an existing File System. Keep the two owner interfaces and protocols separate. See the [SDK spec](../spec.md).

**Blocked by:** [SDK 02 — Open a WebRTC transport between approved Peers](02-open-webrtc-transport.md).

**Status:** ready-for-agent

**Work status:** open

- [ ] A public KV workflow reconnects after offline updates and deletes, converges without duplicates, and retains history over restart.
- [ ] A public File System workflow receives metadata and can separately fetch and read the actual file bytes. Metadata completion does not imply content is local.
- [ ] Real browser tests exercise both owner interfaces. Use existing bindings where possible; expose a missing owner operation in its package instead of adding another protocol.
- [ ] Do not add a common store interface, rewrite native Iroh, or claim new Full/FUSE or browser-to-native support.
