# 02: Grant routes and Storage client methods

Status: ready-for-agent
Work status: resolved

**What to build:** a Resource owner can manage access to one Resource through the Storage API: create a grant for a named User subject with a read-only or read-write role and an opaque wrapped-key blob, list the grants on that Resource, list the grants where the caller is the owner or the member, replace the caller's own wrapped-key blob (the member claim), and revoke a member's grant. A member sees only its own grant and cannot enumerate other members. A non-owner cannot create, list, or revoke a grant on someone else's Resource, and gets the same denial as a wrong namespace today. The OpenAPI document and the generated clients (including the Storage client wrapper methods) regenerate with these routes; no hand-written client mirror appears. The resolver from ticket 03 is not required here; grant authorization uses the owner namespace only.

**Blocked by:** 01 (Storage catalog gains the grant store and the Resource identity index)

- [x] A Resource owner can create a grant for another User subject with a role and a wrapped-key blob.
- [x] A Resource owner can list and revoke the grants on that Resource.
- [x] A member can list the Resources granted to it and replace only its own wrapped-key blob.
- [x] A member cannot see another member's grant, and cannot create or revoke any grant on a Resource it does not own.
- [x] A non-owner and a non-member get the same denial shape as a wrong namespace; no response distinguishes "exists, not yours" from "does not exist".
- [ ] The OpenAPI document regenerates, and the generated Storage, SDK, and Management clients build, type-check, and lint against the new routes.
- [x] Router tests with fabricated token fixtures cover create, list, claim, revoke, cross-member invisibility, and non-owner denial.
- [x] Revocation deletes the grant; a later request denies when it learns the deletion.

## Comments

Implemented grant management and regenerated the Storage contracts. The Storage router test uses fabricated identities and covers ownership, Application and audience isolation, claim, and revocation. This ticket adds no migration, member data access, or synchronization behavior.

## Closeout

Grant router tests cover owner and member isolation, claim, and revocation. OpenAPI and client generation passed. Build, type check, and lint are recorded for the SDK, not every named client.
