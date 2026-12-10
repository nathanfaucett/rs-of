# 10: Register filesystems for native direct Chain sync

**What to build:** Let application developers register filesystems with the Chain SDK and synchronize native metadata and content through the existing filesystem Transport and FileSessionService contracts.

**Blocked by:** 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

- [ ] A caller can register a filesystem with an exact Chain UUID, application protocol, stable data-store ID, kind, and protocol version.
- [ ] An authorized Peer can introduce a supported filesystem absent locally without exposing arbitrary host paths.
- [ ] Native Peers reconcile paths, stable file identities, metadata, content revisions, and deletion tombstones through the public filesystem interfaces.
- [ ] Filesystem metadata and file-content sessions use bounded, separately authorized transport paths.
- [ ] Full Residency acceptance requires explicit content materialization; metadata completion cannot report that all content is locally available.
- [ ] Offline create, write, truncate, delete, and no-replace rename operations converge through the real Linux Full scenario after restart and reconnect.
- [ ] Passthrough and missing-content behavior remain explicit and are not inferred from successful metadata exchange.
- [ ] Wrong Resource claims and active-session revocation deny later metadata, content, and apply operations without remote-erasure claims.
- [ ] The existing native mount or process acceptance path passes through public interfaces without adding an engine-internal test synchronization API.
