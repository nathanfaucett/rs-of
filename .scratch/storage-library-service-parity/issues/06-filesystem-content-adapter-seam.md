# 06: Filesystem content adapter seam

**What to build:** The filesystem keeps metadata, revision identity, residency, and digest validation independent of content publication and fetch adapters. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [x] A public filesystem content seam supports native and browser content publication and fetch without exposing provider SDK objects.
- [x] Upload and fetch remain revision-bound and validate the complete content digest before publication.
- [x] Metadata convergence does not imply that content is locally retained or available.
- [x] Full and Passthrough residency behavior remains explicit for local and remote operations.
- [x] Existing native and browser filesystem tests pass through public handles rather than content implementation internals.
