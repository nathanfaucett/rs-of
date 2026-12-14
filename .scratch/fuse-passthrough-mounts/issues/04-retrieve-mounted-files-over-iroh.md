# 04: Retrieve mounted files from a Device over Iroh

**What to build:** A User can mount a selected Passthrough Replica through the actual Storage runtime and retrieve an accessed file from an authorized Full provider on another Device over Iroh. The same mount operations work with real Device approval, exact Selection, Resource access, operation policy, and the current digest-and-length filesystem protocol.

**Blocked by:** 03: Mount Passthrough files through an injected retriever

**Status:** ready-for-agent

**Work status:** open

**Current evidence:** Storage already supplies authorized Iroh filesystem metadata exchange and remote file sessions. The generic on-demand mount is supplied by the blocking ticket. No production composition currently connects that mount retriever to the Storage Iroh transport, and earlier Full-mount qualification does not cover the current Passthrough or integrity contracts.

- [ ] Storage composition supplies an on-demand mount retriever that delegates to the exact-revision authorized fetch operation without moving transport or policy ownership into FUSE.
- [ ] Retrieval selects only a currently reachable advertised Full provider on the intended connection and preserves the exact User/Application/Resource-kind/Resource-ID/Device boundaries.
- [ ] Device approval, exact Selection, Resource access, namespace validation, and per-operation policy are rechecked at existing admission and execution boundaries; a mounted path creates no alternate access route.
- [ ] A real Linux acceptance scenario composes actual Storage runtimes, two native Replicas, authorized Iroh transport, and the public on-demand FUSE mount.
- [ ] The scenario synchronizes Passthrough metadata without content, proves correct attributes and directory iteration without transfer, then opens and offset-reads exact current bytes through the mount.
- [ ] The scenario proves sibling content is not prefetched, retrieval leaves Residency unchanged, retained reads work after provider shutdown, and unavailable content returns an I/O error rather than empty success.
- [ ] Learned denial, deselection, Device revocation, and provider unavailability preserve prior visible data and produce their established mount errors; no immediate global revocation or remote-erasure claim is added.
- [ ] A Passthrough Replica with cached content remains unable to serve remote open/read operations under the Storage Full-provider rule.
- [ ] Mixed-mount Full writes and Passthrough `EROFS`, shared concurrent retrieval, stale revisions, digest/length mismatch, cancellation, and unmount during transfer receive covered behavior at the real owner boundary.
- [ ] The test uses the current versioned metadata and stream protocols and proves no old protocol is silently accepted.
- [ ] Focused Storage and FUSE tests, explicit real-kernel qualification, formatting, Clippy, CRAP, and change-appropriate broader checks pass or have explicit unrun limits recorded.
- [ ] Current documentation names the exact tested Linux/Iroh/Passthrough workflow and retains all broader synchronization, platform, revocation, and M4 qualification limits.

**Non-goals:** No remote Storage WebSocket variant, transparent multihop forwarding, arbitrary-provider fallback, automatic metadata synchronization, background whole-Replica download, Passthrough writes, distributed locking, or blanket multi-Device convergence claim.
