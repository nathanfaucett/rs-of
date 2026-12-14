# 02: Fetch an exact Content Revision

**What to build:** An application can ask the authorized fetch path to materialize one expected Content Revision, rather than whichever revision is current at an unchecked later point. If metadata changes before or during transfer, the caller receives a stale-revision failure and never receives substituted bytes. This gives a future mounted file handle a revision-safe retrieval operation.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** open

**Current evidence:** The session executor already fetches a file's current revision from a reachable advertised provider and publishes verified content. Its public fetch operation does not require an expected revision. Local handles and mounted reads are revision-bound, so the mount cannot safely compose with the current unchecked fetch boundary.

- [ ] The public authorized fetch operation accepts stable file identity and an expected Content Revision while retaining path validation needed to resolve the owning entry.
- [ ] An already local exact revision completes without opening a provider connection or changing Residency.
- [ ] A missing expected revision, mismatched file identity, or changed current revision returns `StaleRevision` without substituting another revision.
- [ ] A metadata change during transfer prevents the fetched bytes from being returned or published as the newly current revision.
- [ ] Provider selection still requires a reachable provider advertised by current metadata and uses the existing operation admission, execution, cancellation, digest, and staged-publication boundaries.
- [ ] Failure or cancellation preserves the previous visible Content Revision and previously retained valid bytes; incomplete staging receives existing cleanup behavior.
- [ ] Successful exact-revision fetch publishes durable local content without changing Full/Passthrough Residency or enabling a Passthrough provider to serve remote content.
- [ ] Focused tests cover absent local content, already retained content, wrong expected revision, concurrent metadata change, provider denial, cancellation, and interrupted publication through public owner APIs.
- [ ] Existing current-revision fetch and explicit Full promotion use the exact-revision boundary internally so no parallel unchecked fetch implementation remains.
- [ ] Rustdoc and current contracts describe exact-revision success and failure behavior without claiming FUSE or additional transport qualification.

**Non-goals:** No mount API, synchronized-size schema work, automatic retry loop, background prefetch, new transport, new provider-selection policy, or remote write behavior.
