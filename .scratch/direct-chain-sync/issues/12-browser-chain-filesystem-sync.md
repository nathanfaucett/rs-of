# 12: Qualify browser filesystem direct sync

**What to build:** Extend the selected browser transport and filesystem browser bridge so browser Peers synchronize filesystem metadata and retrieve actual content through the Chain SDK.

**Blocked by:** 10 — Register filesystems for native direct Chain sync; the selected browser path from 06 — Qualify the Iroh WASM browser candidate or 07 — Implement the WebRTC browser fallback.

**Status:** ready-for-agent

- [ ] The public browser filesystem wrapper exposes the existing metadata and file-session synchronization bridge with typed lifecycle and error behavior.
- [ ] Browser and native Peers complete mutual authenticated admission before metadata, file operations, or content are exchanged.
- [ ] Filesystem metadata converges into browser persistence while stable file identities and content revisions remain intact.
- [ ] Explicit content retrieval materializes the expected revision into browser content storage and survives reload.
- [ ] Metadata-only completion is visibly distinct from Full content availability and cannot satisfy a Full Residency acceptance check.
- [ ] File sessions enforce operation authorization, revision checks, content limits, cancellation, and active-session revocation.
- [ ] Wrong filesystem identities, malformed operations, unexpected chunks, and unavailable providers fail without publishing partial content revisions.
- [ ] Real browser-native acceptance runs through the selected transport and records browser persistence and platform limits.
