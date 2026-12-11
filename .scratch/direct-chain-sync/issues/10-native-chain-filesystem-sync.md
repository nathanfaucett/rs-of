# 10: Register filesystems for native direct Chain sync

**What to build:** Let application developers register filesystems with the Chain SDK and synchronize native metadata and content through the existing filesystem Transport and FileSessionService contracts.

**Blocked by:** 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

**Work status:** resolved

- [x] A caller can register a filesystem with an exact Chain UUID, application protocol, stable data-store ID, kind, and protocol version.
- [x] An authorized Peer can introduce a supported filesystem absent locally without exposing arbitrary host paths.
- [x] Native Peers reconcile paths, stable file identities, metadata, content revisions, and deletion tombstones through the public filesystem interfaces.
- [x] Filesystem metadata and file-content sessions use bounded, separately authorized transport paths.
- [x] Full Residency acceptance requires explicit content materialization; metadata completion cannot report that all content is locally available.
- [x] Offline create, write, truncate, delete, and no-replace rename operations converge through the real Linux Full scenario after restart and reconnect.
- [x] Passthrough and missing-content behavior remain explicit and are not inferred from successful metadata exchange.
- [x] Wrong Resource claims and active-session revocation deny later metadata, content, and apply operations without remote-erasure claims.
- [x] The existing native mount or process acceptance path passes through public interfaces without adding an engine-internal test synchronization API.

## Verification and shared seams

- Base: `0caee701` on `direct-chain-sync`, which contains issue 04.
- Native SDK tests exercised exact registered IDs, introduction without a remote host path, metadata without resident bytes, explicit fetch, and revocation at active import, read, and publication boundaries. Revocation does not erase delivered data.
- The Linux Full test used separate peer processes, persisted ChainTrust in an isolated Secret Service, explicit loopback Iroh addresses, and real FUSE mounts. Both peers restarted, edited while the other process was absent, then reconciled and materialized content before mounting again. No relay, WAN, Passthrough mount, or other OS was qualified.
- Shared SDK edits wire the filesystem ALPNs into native bind, add the registry and exports, hand authenticated streams out of the existing wire, and reuse the native process test harness. Filesystem-specific logic and tests are in their own modules.
- `file-system` owns one-shot snapshot reconciliation and file-session execution. The Iroh adapter and its tests moved from Storage into `file-system`; Storage retains its existing handshake and wire format. No migration or dual protocol is required.
- Focused native SDK and filesystem library tests, Linux mount acceptance, SDK/filesystem Clippy and feature-powerset checks, and Storage `independent` build passed. Storage `network` without `independent` still fails at the pre-existing `server_common::random_capability` feature boundary. Workspace CRAP coverage was not run.

## Comments

Resolved on the recorded local Linux Iroh/FUSE evidence above. No new mount run
was made at `baf9f0cf`.
