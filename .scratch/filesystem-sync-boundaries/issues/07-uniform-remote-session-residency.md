# 07: Apply one Residency rule to every remote session operation

**What to build:** Define and enforce the Storage remote-session Residency rule in one place for every operation. Authorized directory open and scan expose metadata on either Residency. File open, read, and write require Full Residency. Close always releases an admitted handle, including after demotion. Explicit authorized content fetch may still publish content onto a Passthrough Replica. The filesystem crate's local write checks remain a second layer, and Device/Selection authorization is unchanged.

**Blocked by:** 02 — Replace metadata gossip with checked incremental sync.

**Status:** ready-for-agent

Work status: resolved

- [x] One Storage decision covers open, read, write, scan, close, snapshot exchange, and content publication instead of gating only open and read.
- [x] An authorized peer can open and scan directory metadata on Full and Passthrough paths, matching the metadata already available through snapshot exchange.
- [x] File open, read, and write on a Passthrough path are denied before content transfer or mutation; the local crate still rejects Passthrough writes independently.
- [x] Full-Residency file open, read, write, and directory scan retain their current behavior for authorized peers.
- [x] Demotion during an established session denies later file content operations but still permits handle close and metadata-only operations; no handle is trapped by cleanup denial.
- [x] Explicit authorized fetch and `PublishContent` can materialize the current revision on a Passthrough Replica without weakening remote write rules; this intent is documented and tested.
- [x] Revocation, deselection, namespace, local-copy, and exact Selection checks are unchanged and continue to run independently of Residency.
- [x] Native transport and storage-server integration tests cover every session operation on both Residencies and a mid-session Full-to-Passthrough transition.
- [x] Documentation states the rule once and removes conflicting or incomplete wording.

**Current evidence:** The native Storage operation policy currently adds a Full-Residency requirement only for remote open and read. Remote write relies on the crate's separate local check, scan has no explicit Storage rule, and content publication has no documented Residency intent. No privilege escalation was found, but the owning layer's rule is incomplete.

## Comments

Implemented the shared Storage operation policy. Native tests cover an established Iroh session across demotion. Storage WebSocket tests cover explicit fetch publication on Passthrough and denied download until Full. See the [current session rule](../../../services/storage-service/docs/sync-architecture.md#remote-file-system-session-residency).
