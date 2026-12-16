# 08: Real-backend two-actor share acceptance

Status: ready-for-agent

**What to build:** the existing real-backend Chromium acceptance spec gains the two-actor share workflow against the local unified composition, with one User as the owner and a second User as the member. The spec drives the full flow: the owner invites, the member submits its public key and accepts, the owner's unlocked application wraps the vault key, the member unlocks with only its own password, both Users' edits converge, a read-only member is denied writes, and a revoked member's later exchange is denied. The spec also proves the server boundary: it reads the SQL rows through authorized Storage operations and checks the server persistence for the raw test secrets and for any vault key or password. Unit tests, router tests, and mocked-client tests alone do not qualify this workflow.

**Blocked by:** 06 (Owner invite flow and member management), 07 (Member joins a shared vault), and the shared Storage Resource plan's member sync sessions (04 there) and shared inventory (06 there).

- [x] The acceptance spec runs two browser profiles with two Users against one local unified composition.
- [x] The owner invites, the member submits and accepts, and the member unlocks with only its own password.
- [ ] Edits from both Users converge after each wakeup or reconnect.
- [ ] A read-only member's write attempt is denied and the vault stays correct for both Users.
- [ ] A revoked member's later exchange is denied, and the member's local copy still unlocks offline.
- [ ] The spec reads server rows through authorized Storage operations and finds no raw test secret, vault key, or password in the server persistence.
- [ ] The existing offline, device, and extension acceptance specs still pass.
- [x] The recorded qualification limits are explicit: local composition only, Chromium only, no claim of continuous delivery or offline convergence beyond the tested path.

## Blocker resolved (2026-12-15)

The Storage Resource grant contract change is on the `shared-vault-access` integration branch.
The contract carries the four grant states (`pending`, `keyed`, `ready`, `claimed`) and a member
`publicKey` field, with separate member-key and wrapped-key routes: the owner creates a pending
grant, the member submits its public key, the owner wraps the vault key, and the member claims.

## Qualification limits

The local Chromium run reached invite, public-key submission, wrapping, claim, and unlock with the member's password. First synchronization can reject the member's database with `History record identity collision`: join inserts a vault metadata row locally, with the same vault ID as the owner row but a different history row identity. The member could not read the owner's note. Restore the owner's metadata from its history rather than writing a competing metadata row. Convergence, read-only denial, revocation, and persistence checks remain unqualified by this run. No claim of continuous delivery or wider offline convergence.

Offline and extension suites passed. The device suite passed 11 of 12 cases; the known Room-restore case from ticket 05 failed at unlock. The single-User real-backend sync run did not finish within the 100-second command limit after the rebase.
