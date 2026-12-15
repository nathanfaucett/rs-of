# Shared Storage Resources: an owner User and members with access

Status: ready-for-agent
Work status: resolved

Revises a documented non-goal in `docs/goal.md` (cross-User Resource shares) and extends the north-star workflow. It does not change the M2 or M3 qualification claims in `README.md`.

## Problem Statement

Today a Resource belongs to exactly one `(User subject, Application)` namespace. Storage derives that namespace from the caller's verified access token and opens the Resource only for that subject. No second User can read or write a Resource that another User owns.

The password-manager reference application must let a User share a vault with other Users through the cloud provider. The server must authorize a second User against a Resource that stays in the first User's namespace. Today that is impossible: every catalog read, SQL batch, KV call, filesystem operation, sync session, and inventory entry assumes that the caller subject is the owner subject.

## Solution

A Resource keeps one owner namespace. It gains members: named Users with access, each with a role. Storage resolves the caller's access per Resource. It never interprets the key material that a member record carries.

1. A Resource Member is a User subject with access to one Resource. A Resource Grant is that member record. Each grant has a role: read-only or read-write. The owner always has full access.
2. The Storage catalog gains a Resource identity index: `(Resource kind, Resource ID)` to the owner scope. Access resolution is one step: caller subject plus Resource kind and Resource ID gives the owner scope and the caller's role, or denial.
3. A grant stores an opaque wrapped-key ciphertext blob. Storage stores, moves, and deletes it. It does not parse or interpret it.
4. Every resource path resolves through the same helper: SQL batch and catalog routes, the sync WebSocket session, KV routes, filesystem routes and socket, and the caller-scoped inventory list. The owner path is unchanged. A read-only member can only Pull on the sync WebSocket; write actions stay denied. A non-member gets the same denial as a wrong namespace today.
5. Deleting a Resource stays owner-only. A learned grant removal or Resource deletion blocks later work. It does not erase copies already delivered, and it does not transfer Resource Ownership.
6. The application SDK can attach a named local SQL database to a known Resource ID, not only to a creation key in the caller's own namespace.

Compatibility decision: the project is unreleased. Grant tables start empty, so there is nothing to migrate. No version fields, no migration path, no legacy aliases, and no dual implementations. Old contracts break freely.

## User Stories

1. As a Resource owner, I want to give another User read-write access to one of my Resources, so that we can work on the same data through the cloud provider.
2. As a Resource owner, I want to give another User read-only access to one of my Resources, so that they can follow my data without changing it.
3. As a Resource owner, I want my own access to stay exactly as it is today, so that nothing about owning a Resource changes.
4. As a Resource owner, I want to remove a member's access, so that a former collaborator cannot continue to synchronize after I revoke the grant.
5. As a Resource owner, I want to be the only actor that can delete a Resource, so that members cannot tombstone data they do not own.
6. As a member with write access, I want to open, read, write, and synchronize the owner's Resource with my own token, so that my edits converge with the owner's.
7. As a member with read access, I want to Pull the owner's Resource but never write to it, so that the owner's data stays authoritative.
8. As a member, I want my grant to carry one opaque wrapped-key value that only my application can use, so that the server never needs my vault password or key material.
9. As a member, I want to replace my wrapped-key value with one that my own password unwraps, so that I can unlock the Resource later without any invite secret.
10. As a User with no grant, I want the same denial for another User's Resource as I get for a wrong namespace today, so that Resource existence does not leak to strangers.
11. As a member, I want another member's grant to be invisible to me, so that members cannot enumerate each other.
12. As a Device administrator, I want to select a shared Resource for one of my Devices under the owner's User, so that native replication keeps the exact `(Device, owner, Application, kind, Resource ID)` tuple.
13. As a Device administrator, I want the inventory to show me the Resources shared with a User, so that I can find a shared Resource for placement.
14. As an application developer, I want to attach a local database to a Resource by its ID, so that a member can synchronize a Resource that lives in another User's namespace.
15. As an application developer, I want the creation-key behavior for my own Resources to stay unchanged, so that my own sync path does not change.
16. As a maintainer, I want all access decisions in one resolver, so that a new resource route cannot forget the membership check.
17. As a maintainer, I want grant data in the Storage catalog, so that Storage stays the owner of Resource access per the target architecture.
18. As a maintainer, I want no migration and no version negotiation in this change, so that the code has one current behavior.
19. As a maintainer, I want the member's wrapped key to be opaque to Storage, so that a server compromise does not weaken the application encryption.
20. As a maintainer, I want revocation to keep today's semantics, so that the revocation documentation stays true: learned denial, no remote erasure, no ownership transfer.
21. As a maintainer, I want the sync WebSocket direction check to use the settled role, so that a read-only member cannot Push.
22. As a maintainer, I want existing Rust tests that assume caller-equals-owner to fail if they are not updated, so that no path silently skips the membership check.

## Implementation Decisions

### Grant model and storage

- Grants live in the Storage catalog beside the SQL and KV catalogs. A grant row is `(Application, Resource kind, Resource ID, member subject, role, wrapped-key blob, creation state)`. One row per member per Resource. Revocation deletes the row; a later sync or read denies when it learns the deletion.
- Roles are read-only and read-write. There are no folder-level or row-level permissions. In-vault row permissions are out of scope because server content is opaque.
- The owner of a Resource is the only actor that can create or delete a grant for it. The owner's own access is not a grant row; it comes from the namespace.
- The member subject is a User subject string. The owner learns it out of band, because Storage has no application-scoped user directory. The member proves control of the subject with its own token at first use. No new user directory endpoint is added in this spec.
- The wrapped-key blob is set when the grant is created and replaced when the member claims it. Both operations write opaque bytes. Storage validates only lengths and encoding, never content.

### Access resolution

- The catalog gains a Resource identity index from `(kind, Resource ID)` to `(owner subject, Application)`. This index serves every resolution and a non-member denial.
- One resolver returns the owner scope plus the effective role for a caller, or denial. It checks owner first, then grants, and clamps the effective actions to the minimum of the token actions and the grant role.
- A denied or unknown Resource behaves exactly like a wrong namespace today: the same status codes, the same abort reasons on the sync WebSocket. No response distinguishes "exists but not yours" from "does not exist".
- The effective scope for all open, copy, and fence operations stays the owner scope. The physical replica layout (`<owner subject>/<Application>/<Resource ID>`) does not change, local-copy fences stay owner-scoped, and members do not create a second physical copy on a shared server.
- Resource deletion stays owner-only and stays tombstoned in the owner namespace. A member's access check reads the owner catalog row, so a learned tombstone denies the member.

### Route and session changes

- SQL routes: catalog reads, creation-key lookup, and batch execution resolve through the resolver. Creation and creation-key derivation keep using the caller's own namespace; a member cannot mint a Resource in another namespace.
- The sync WebSocket session resolves the store ID through the resolver, and the direction check uses the effective role: a read-only member gets Pull only. The mid-session recheck also re-resolves, so a learned revocation stops an open session.
- KV routes, filesystem routes, and the filesystem socket adopt the same resolver through the shared authorization helper they already use.
- Caller-scoped inventory and list routes return own Resources plus Resources where the caller is a member, each entry marked with the owner subject and the member role. Route shapes otherwise stay the same.
- Selection is unchanged. Its tuple keeps the owner subject, and a Device administrator selects a shared Resource under the owner subject. Native replication stays gated on Selection and Device approval, not on grants, because that matches the current target architecture and keeps independent Nodes free of a grant copy. This is a recorded boundary decision, not an omission.
- Management inventory queries grow a shared-membership result. Route parameters stay compatible in shape: the same query keeps working and returns more rows for the caller's own subject.

### SDK and contract changes

- The application SDK gains an attach option that supplies a known Resource ID instead of resolving a local database name as a creation key. The creation-key path stays for the owner's own database.
- New routes and fields flow through the OpenAPI document and the generated clients in the same change. No hand-written client mirrors appear.

### Boundaries

- No engine, protocol, persisted-catalog, or replica-layout changes beyond the new grant table and the identity index. The sync wire protocol framing and messages do not change.
- No IdP, Device, or Management ownership changes. Management permission still authorizes administration; Storage still owns Resource access.
- No KV, filesystem, or other-kind end-to-end share acceptance in this spec. The resolver covers those kinds, and handler-level tests cover them, but the user-workflow acceptance is SQL and the sync WebSocket.
- No Management app UI change in this spec. The inventory contract change prepares it; the UI is a small follow-up issue.
- No key cryptography, no invite or join user flow, and no local vault model change. Those are the second plan and are tracked separately.

## Testing Decisions

Good tests exercise external behavior through existing public seams: Storage HTTP routes, the sync WebSocket protocol, the catalog, and the generated clients. No new internal test seam is introduced, and the ideal number of seams is one: the Storage router surface.

- **Route and session authorization:** the existing Storage router test pattern with fabricated token introspection fixtures (the current resources, sync authorization, and sync test modules are the prior art). Tests assert: a member can read and write, a read-only member can Pull and cannot Push or write, a non-member gets the same denial as a wrong namespace, another member's grant is invisible, a revoked member is denied on the next session and mid-session recheck, a member is denied after a learned Resource deletion, only the owner deletes a Resource or a grant, and a member cannot create or create-key a Resource in another namespace.
- **Catalog:** the existing catalog test modules are the prior art for namespace isolation and tombstone behavior. New tests assert the identity index resolves one owner scope per `(kind, Resource ID)`, grant rows persist and delete, and owner-scope isolation and tombstone absorption still hold.
- **Contracts:** the OpenAPI document regenerates in the same change, and the generated Storage, SDK, and Management clients build, type-check, and lint. The client seam proves the new routes and fields are reachable without hand-written mirrors.
- **SDK attach:** the existing storage-sync-client and SDK vitest suites are the seam for the store-ID attach option. Tests assert the peer resolves the supplied ID, keeps using the creation key when no ID is supplied, and reports token failures without leaking server detail. No new seam is added.
- **Independent process:** the existing system-process scenarios gain a second User actor for member read, member write, and revoked-member denial.
- **Deferred by design:** the real-backend browser accept/claim/converge/revoke workflow is the second plan's completion gate. Router and contract tests alone do not qualify that user workflow, per project validation policy.

Qualification limits to record: no browser or WAN qualification comes from this spec; KV and filesystem share acceptance follow the same resolver but are not browser-qualified here; revocation does not promise remote erasure or immediate global blocking.

## Out of Scope

- Vault cryptography, per-User key slots, the invite and join user flow, per-vault local databases, backup format, and Room binding changes. These are the second plan.
- Engine, sync-framing, or sync-protocol changes; Device, IdP, or Management ownership changes.
- Selection semantics or native replication gating changes.
- KV, filesystem, or other-kind end-to-end share acceptance in a browser.
- Management app UI for shared Resources (a follow-up issue prepared by the inventory contract change).
- A user directory service or any new identity surface.
- Migrations, version fields, compatibility shims, or legacy aliases.

## Further Notes

- This plan adds four glossary terms: Resource Member, Resource Grant, member role, and access resolution. Definitions belong in the Storage glossary; the architecture document's ownership table and the three-check section (identity, Resource access, replica placement) need a matching update, because Resource access now means "owner or settled member role".
- The goal document's non-goal list and north-star workflow need updates with this work, or the documentation will contradict the shipped contract.
- Deferred open question for the second plan: how the owner learns the member's User subject. This spec deliberately keeps the grant subject-based and out of band, matching the existing sync-code UX pattern.

## Comments

Implementation closed. This does not qualify the Password Manager share and unlock workflow or change M2/M3 qualification.

- Catalog: 45 passed. Integrated Storage before SDK/docs: 87 passed, 1 ignored. Review: 59 focused tests passed, OpenAPI/client generation, and strict Clippy with `--no-deps`.
- SDK tests, build, type check, and lint passed. Latest Chromium SDK run: 29 passed after earlier flakiness. This was not a shared-workflow browser run.
- New independent-process shared SQL and private-root tests passed. Five existing scenarios returned Management HTTP 403 before Storage. Source shows unchanged token fixtures; no baseline binary run confirmed that the failures predate this change.
- Workspace `just test` and `just crap` were incomplete. Strict Clippy with dependencies reports warnings in generated code.
- No shared-workflow browser or WAN qualification, KV or filesystem end-to-end sharing qualification, immediate global revocation, or remote erasure.
