# 01: Synchronize File Entry content length

**What to build:** An application can obtain the correct regular-file size from synchronized File Entry metadata without holding the file's content locally. Every content mutation and transfer validates that declared size together with the existing Content Revision digest. This supplies trustworthy offline Passthrough attributes without making lookup or attribute operations download content.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** open

**Current evidence:** File Entry metadata carries identity, revision, kind, mode, and digest but no content length. The FUSE adapter obtains size by querying the local content store, which cannot describe unavailable Passthrough content. The affected formats are unreleased and require an explicit breaking compatibility decision.

- [ ] Regular File Entry metadata carries its complete Content Revision length through the public metadata API, native and browser persistence, and native and WebSocket metadata exchange.
- [ ] A metadata-only Passthrough Replica reports the correct size after synchronization without publishing or reading the referenced content.
- [ ] Directory metadata has no regular-file content length and retains existing directory behavior.
- [ ] Create, write, offset write, append, truncate, rename, and reconciliation preserve or update content length atomically with the owning Content Revision and digest.
- [ ] Fetch, upload, download, and publication validate both declared length and digest against the exact staged bytes before metadata or visible content changes.
- [ ] A length or digest mismatch discards staged content, preserves the previous visible revision, and produces the established integrity failure.
- [ ] Reopen and interrupted-publication recovery preserve valid declared lengths and remove invalid or unreferenced staging through the existing owner boundary.
- [ ] All affected persisted and wire protocol versions reject old formats explicitly. No migration, dual decoder, compatibility shim, or silent default length is added.
- [ ] Generated contracts and current documentation describe the new metadata and compatibility decision without claiming Passthrough mount support from this ticket alone.
- [ ] Focused native, browser, native-transport, and WebSocket metadata and integrity tests pass, followed by the required broader Rust and generated-contract checks for the touched owners.

**Non-goals:** No FUSE API or mount behavior change, on-demand retrieval, new authorization rule, background materialization, remote range read, or support claim beyond synchronized content-length metadata.
