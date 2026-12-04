# 04: Configure filesystem Residency per Device from Management

Status: ready-for-agent

**What to build:** An authorized operator can select a Device and set Full or Passthrough Residency for a filesystem Resource in Management. The target Device applies the mode through the existing Residency operation and `offs` enforcement.

**Blocked by:** 03: Give each filesystem Resource its own offs Replica.

- [ ] From Management, configure one selected Device as Full and another as Passthrough for the same filesystem Resource. Show the target Device's reported mode. Confirm that an update does not affect another Device or filesystem Resource.
- [x] Passthrough retains nested directory metadata without retaining file contents, denies writes, and reads the requested Content Revision from an authorized available Full provider. If no provider can serve it, show content unavailable, not an empty file.
- [ ] A Residency change does not create Selection, override authorization, or guarantee that content is available or cleanup has finished. Denied requests do not change the target mode. An unselected Device gets no Replica.
- [ ] Reuse the current Residency owner and authorization rules. Do not add a second policy store, edit remote disk paths, or add SQL/KV Residency. Verify the Management flow against two real Devices and the existing filesystem owner contract.

Advances M3: Two-Device offline use and administration. The current Management control applies to the local native desktop owner only; configuring another Device is part of this ticket.

## Comments

Work status: blocked. The native exact-revision Passthrough test passed. Join approves a Device but does not start a Storage runtime on it, so Management cannot apply or read back Residency on the target Device. No remote setting is reported as successful.
