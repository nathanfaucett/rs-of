# 12: Qualify browser filesystem direct sync

**What to build:** Extend the selected browser transport and filesystem browser bridge so browser Peers synchronize filesystem metadata and retrieve actual content through the Chain SDK.

**Blocked by:** 10 — Register filesystems for native direct Chain sync; the selected browser path from 06 — Qualify the Iroh WASM browser candidate or 07 — Implement the WebRTC browser fallback.

**Status:** ready-for-agent

**Work status:** resolved

- [x] The public browser filesystem wrapper exposes the existing metadata and file-session synchronization bridge with typed lifecycle and error behavior.
- [x] Browser and native Peers complete mutual authenticated admission before metadata, file operations, or content are exchanged.
- [x] Filesystem metadata converges into browser persistence while stable file identities and content revisions remain intact.
- [x] Explicit content retrieval materializes the expected revision into browser content storage and survives reload.
- [x] Metadata-only completion is visibly distinct from Full content availability and cannot satisfy a Full Residency acceptance check.
- [x] File sessions enforce operation authorization, revision checks, content limits, cancellation, and active-session revocation.
- [x] Wrong filesystem identities, malformed operations, unexpected chunks, and unavailable providers fail without publishing partial content revisions.
- [x] Real browser-native acceptance runs through the selected transport and records browser persistence and platform limits.

## Qualification limits

The optional WebRTC path qualifies browser pulls from a registered native
provider in local Chromium. Browser storage uses IndexedDB for metadata and
OPFS for content. The acceptance fixture uses direct SDP exchange, not public
signaling or TURN. Metadata reconciliation alone is not Full Residency.

## Comments

The separate SQL transport gate was later resolved in 07. This does not add
filesystem TURN, rendezvous, or browser Full Residency coverage.
