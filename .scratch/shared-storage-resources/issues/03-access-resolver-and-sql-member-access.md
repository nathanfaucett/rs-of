# 03: Access resolver and SQL member access

Status: ready-for-agent
Work status: resolved

**What to build:** one central resolver replaces every "caller equals owner" assumption on the SQL paths. The resolver takes the caller's verified authorization, the Resource kind, and the Resource ID, and returns the owner scope plus the effective role, or denial. Effective actions are the smaller of the token actions and the grant role. With the resolver in place, a member with read-write access can open the owner's SQL Resource by ID and run read and write batches with its own token. A member with read-only access can read but every write action is denied. A non-member gets the same denial as a wrong namespace today. Resource creation and creation-key derivation keep using the caller's own namespace, so a member cannot mint a Resource in another namespace. Only the Resource owner can delete a Resource. No response shape changes for the owner.

**Blocked by:** 01 (Storage catalog gains the grant store and the Resource identity index)

- [ ] A single resolver in the Storage router returns the owner scope and effective role for a caller, kind, and Resource ID, or denial; every SQL route uses it.
- [x] A read-write member reads and writes the owner's SQL Resource by ID with its own token.
- [x] A read-only member reads and is denied on every write action.
- [x] A non-member is denied exactly like a wrong namespace, with no existence leak.
- [x] Creation and creation-key derivation still derive from the caller's own namespace; a member cannot create or create-key a Resource in another namespace.
- [x] Only the owner can delete a Resource; a member delete is denied.
- [x] The physical open path, copy path, and local-copy fences stay owner-scoped; a member opens the owner's copy and creates no second copy.
- [x] Router tests with fabricated token fixtures cover member read, member write, read-only clamping, non-member denial, and owner-only deletion.

## Comments

Implemented for SQL HTTP access by Resource ID. Creation, creation-key lookup, and listing remain caller-scoped. Shared listings and WebSocket/KV/filesystem adoption are separate tickets. No wire or persisted-data change.

## Closeout

SQL router and independent-process tests cover owner-scoped member access, role limits, and denial. ID-based access uses the resolver; creation and creation-key lookup stay caller-scoped, and listing uses membership discovery. The literal all-routes check does not apply.
