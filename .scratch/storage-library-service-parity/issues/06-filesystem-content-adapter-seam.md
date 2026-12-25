# 06: Filesystem content adapter seam

**What to build:** The filesystem keeps metadata, revision identity, residency, and digest validation independent of content publication and fetch adapters. See the [spec](../spec.md).

**Blocked by:** 01: SQL public contract conformance.

**Status:** ready-for-agent

- [ ] A public filesystem content seam supports native and browser content publication and fetch without exposing provider SDK objects.
- [ ] Upload and fetch remain revision-bound and validate the complete content digest before publication.
- [ ] Metadata convergence does not imply that content is locally retained or available.
- [ ] Full and Passthrough residency behavior remains explicit for local and remote operations.
- [ ] Existing native and browser filesystem tests pass through public handles rather than content implementation internals.
