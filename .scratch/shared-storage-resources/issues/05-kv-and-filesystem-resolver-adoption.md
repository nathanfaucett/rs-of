# 05: KV and filesystem paths adopt the resolver

Status: ready-for-agent
Work status: resolved

**What to build:** the KV routes, the filesystem routes, and the filesystem metadata socket use the same resolver as the SQL paths. A member with a grant reads the owner's KV or filesystem Resource with its own token; a read-only member is denied every write action; a non-member is denied exactly like a wrong namespace today. Full/Passthrough Residency, local-copy fences, and the filesystem content-provider path keep the owner scope, so a member reads the owner's retained copy and creates no second copy. Browser or WAN end-to-end share acceptance for KV and filesystem stays out of scope; this ticket proves the authorization boundary only.

**Blocked by:** 03 (Access resolver and SQL member access)

- [x] KV route handlers resolve access through the resolver; a member reads, a read-only member cannot write, and a non-member is denied like a wrong namespace.
- [x] Filesystem route handlers resolve access through the resolver with the same behavior.
- [x] The filesystem metadata socket resolves the filesystem ID through the resolver and keeps its mid-session recheck.
- [x] Residency, local-copy fences, and content provision stay owner-scoped; a member opens the owner's copy.
- [x] Router tests with fabricated token fixtures cover KV and filesystem member read, read-only clamping, and non-member denial.
- [x] No change to route shapes, payloads, status codes, or the OpenAPI document from this ticket.

## Closeout

Router and socket tests cover KV and filesystem access and role limits. Review tests cover read-only downloads and owner-only Residency changes. No KV or filesystem end-to-end sharing qualification.
