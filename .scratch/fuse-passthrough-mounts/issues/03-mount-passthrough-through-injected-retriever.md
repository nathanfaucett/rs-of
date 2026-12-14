# 03: Mount Passthrough files through an injected retriever

**What to build:** A Linux User can choose an on-demand mount for a mixed Full/Passthrough File System and use ordinary metadata, open, and offset-read operations. Metadata operations remain offline and report synchronized file sizes. Opening or reading missing content invokes a caller-supplied exact-revision retriever and then reads through the existing local content boundary. Local-only mounting remains the default.

**Blocked by:** 01: Synchronize File Entry content length; 02: Fetch an exact Content Revision

**Status:** ready-for-agent

**Work status:** open

**Current evidence:** The mount currently rejects every non-Full or incomplete Replica, derives size from local bytes, and owns only local handles. Core exact-revision retrieval and synchronized size are supplied by the blocking tickets. This ticket proves the mount tracer bullet with an authorized in-memory provider; actual Storage transport adapters are separate tickets.

- [ ] Public mount configuration exposes local-only and on-demand behavior, with local-only as the default and no implicit transport, credentials, authorization policy, or network access in the FUSE crate.
- [ ] The on-demand configuration accepts an asynchronous retriever bound to stable file identity and exact Content Revision requirements; success guarantees durable local publication of that revision.
- [ ] An on-demand mount admits mixed Full and Passthrough subtrees and missing current content without changing Residency or starting a whole-tree transfer.
- [ ] Lookup, attributes, directory open, and directory iteration use synchronized metadata and correct content lengths without invoking the retriever.
- [ ] File open ensures the opened revision is locally available; read rechecks and uses the same ensure operation if needed, followed by existing revision-bound local reads.
- [ ] Accessing one missing file does not fetch a sibling, fetched bytes remain available offline, and retrieval does not promote the path to Full.
- [ ] Concurrent operations for one missing file identity and revision share one transfer; different revisions never share a result.
- [ ] Adapter mutation, shared-handle, and core execution locks are not held across retrieval. Path identity, revision, Residency, and local availability are rechecked afterward.
- [ ] A metadata change during retrieval returns `ESTALE` rather than combining revisions; no unbounded automatic retry is introduced.
- [ ] Passthrough mutations return `EROFS`, supported Full-path mutations continue to work, and local-only mounts retain all current rejection and offline behavior.
- [ ] Existing error mapping covers unavailable providers, denied operations, stale revisions, cancellation, and integrity failures without false success or false empty files.
- [ ] Unmount prevents new retrieval, cancels adapter waiting, closes adapter-owned handles and work, and leaves the caller's synchronization executor under caller ownership.
- [ ] Real ignored Linux mount tests use an authorized in-memory provider to cover metadata without retrieval, exact bytes, offset reads, sibling non-prefetch, offline retained reads, mixed Residency, shared transfers, stale revisions, denial, cancellation, and clean unmount.
- [ ] Existing local-only real-kernel suites pass without regression, and lower-level tests cover only races and lock behavior that the mount scenario cannot force reliably.
- [ ] Rustdoc and current support documentation describe the new API and in-memory qualification while explicitly leaving Iroh and remote Storage variants unqualified by this ticket.

**Non-goals:** No production Storage transport adapter, synchronized-size implementation, unchecked core fetch API, automatic metadata synchronization, cache eviction policy, background prefetch, remote range streaming, new product UI, or non-Linux support.
