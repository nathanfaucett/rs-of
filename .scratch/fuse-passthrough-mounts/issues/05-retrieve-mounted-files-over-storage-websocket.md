# 05: Retrieve mounted files from remote Storage over WebSocket

**What to build:** A User can mount a local Passthrough Replica and retrieve an accessed current Content Revision from remote Storage through the existing authorized WebSocket download path. The actual remote server, Resource namespace, integrity checks, and local publication participate in the same ordinary Linux mount workflow as the device-to-device variant.

**Blocked by:** 03: Mount Passthrough files through an injected retriever

**Status:** ready-for-agent

**Work status:** open

**Current evidence:** Storage already exposes ordered metadata, upload, and revision-download WebSocket exchanges. Downloads require the existing User authorization and a Full-resident server path. Browser and focused native tests use these flows, but no actual remote Storage retriever is connected to the public on-demand mount supplied by the blocking ticket.

- [ ] Storage composition supplies an on-demand mount retriever backed by the existing ordered WebSocket metadata and exact-revision download contracts without adding a second remote content protocol.
- [ ] The remote adapter resolves only the configured live File System Resource in its verified User/Application namespace and preserves existing token, action, admission, recheck, and deadline behavior.
- [ ] Exact client metadata and expected-revision checks prevent a concurrent remote change from substituting bytes or publishing fetched content as another revision.
- [ ] A real Linux acceptance scenario composes an actual remote Storage server, a local Passthrough Replica, the existing WebSocket exchange, and the public on-demand FUSE mount.
- [ ] The scenario synchronizes metadata without content, proves correct attributes and directory iteration without download, then opens and offset-reads exact bytes through the mounted path.
- [ ] The scenario proves sibling content is not downloaded, retrieval leaves Residency unchanged, retained reads work after server shutdown, and unavailable content returns an I/O error rather than empty success.
- [ ] Invalid or expired authorization, wrong Resource namespace, removed local copy, and denied download produce established failures without partial publication or replacement of prior visible content.
- [ ] The server continues to require Full Residency for downloads; a Passthrough server Replica with cached bytes cannot become a transparent upstream provider.
- [ ] Digest and declared-length mismatches discard staged bytes and preserve metadata and prior content; upload, download acknowledgement, and publication semantics remain unchanged.
- [ ] Mixed-mount Full writes and Passthrough `EROFS`, shared concurrent retrieval, stale revisions, cancellation, deadline expiry, and unmount during download receive covered behavior at the real owner boundary.
- [ ] The test uses current versioned ordered metadata and content protocols and proves no old protocol is silently accepted.
- [ ] Focused Storage and FUSE tests, explicit real-kernel qualification, generated-contract checks, formatting, Clippy, CRAP, and change-appropriate broader checks pass or have explicit unrun limits recorded.
- [ ] Current documentation names the exact tested Linux/remote-Storage/Passthrough workflow and retains all browser, platform, synchronization, authorization, and M4 qualification limits.

**Non-goals:** No Iroh provider variant, changed token action requirements, direct mount without a local Replica, remote range reads, server-side Passthrough chaining, automatic metadata synchronization, background prefetch, Passthrough writes, or product settings UI.
