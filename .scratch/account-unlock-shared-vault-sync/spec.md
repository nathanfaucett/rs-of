# Account unlock and shared vault sync

Status: ready-for-agent

Work status: Resolved

## Problem Statement

A User can have several vaults, but unlock is tied to the selected vault. Owned vaults use the local identity; shared vaults use the signed-in User identity keypair. The two paths do not give the User one unlock for all vaults. In the Chrome extension, **Browser session** ends when Chrome stops the worker, even if the browser is still open.

Shared vaults sync through Storage. Direct browser sync binds a Room to a vault and replaces that vault's Storage connection. A User cannot rely on direct sync when peers are reachable and Storage sync when they are not.

## Solution

Unlock Password Manager once with a master password. Switch between owned and shared vaults without entering it again. Lock the entire Password Manager session at once. Keep local-only and offline use. Keep Sync Server sign-in separate from unlock.

Sharing gives full access to one vault. Each User unlocks that vault with their own master password. Sync Server and direct device-to-device sync exchange the same encrypted history. Neither path needs an unlocked vault or access to its key.

## User Stories

1. As a local-only User, I want to create and switch between vaults with one master password, so that I can use Password Manager without an account or network.
2. As a signed-in User, I want one unlock for my owned and shared vaults, so that switching vaults does not prompt for another password.
3. As a signed-in User with a local vault, I want to choose whether to link it to my account, so that sign-in does not move or expose a vault by surprise.
4. As a User on a new browser profile, I want to restore my vaults through the Sync Server and unlock them with my existing master password, so that I do not set up a second identity by mistake.
5. As a User on a known device, I want to unlock my cached vaults offline, so that a Sync Server outage does not block my work.
6. As a User changing my master password, I want to protect the same User identity keypair with the new password, so that other Users do not need to accept my shared vaults again.
7. As a User who selects **Lock**, I want all vaults locked immediately, so that switching vaults or an in-flight request cannot reveal a secret.
8. As a User who leaves Password Manager idle, I want the inactivity deadline to cover all vaults, so that sync and background status checks do not keep it unlocked.
9. As a Chrome extension User, I want the browser-session unlock to survive popup closure and worker restart, so that Chrome's worker lifecycle does not prompt me for my password.
10. As a Chrome extension User, I want a browser restart to lock Password Manager, so that the unlock does not persist to the next browser session.
11. As a User signing out or switching accounts, I want the previous unlock cleared, so that another account cannot inherit it.
12. As a vault owner, I want to share exactly one vault with another User, so that they get full access to that vault without getting access to my other vaults or learning my master password.
13. As a recipient, I want to accept a shared vault and open it beside my owned vaults, so that I can read and edit it without a second vault password.
14. As a User sharing a vault, I want direct sync when the peer is reachable and Storage sync when the Sync Server is reachable, so that I do not have to switch sync modes.
15. As a User making offline edits, I want edits delivered through either path to converge in one vault, so that changing paths does not create a second copy or duplicate items.
16. As a User who locks Password Manager, I want encrypted changes to remain eligible for sync, so that locking protects secrets without stopping delivery.

## Implementation Decisions

- Use one unlock session per local profile or signed-in User identity. The unlock session owns the User identity keypair access and the active vault handle. Selecting a vault opens it as needed and retires the previous view without locking the identity. Keep per-vault IDs, databases, and keys. Do not reuse an OIDC token as an unlock credential or send the master password to the Sync Server. Scope signed-in identity access to the verified Installation, User, and Application. Do not create a replacement identity while restore is pending or after restore fails.
- Linking an existing local vault is explicit. Preserve its ID, vault key, and encrypted records. Protect its existing key for the account identity instead of rewriting the item history. Preserve the local vault if linking fails. Do not add an automatic data migration or a legacy unlock path. A master password change protects the same User identity keypair with the new password; it does not change the vault keys.
- Apply one lock policy to the unlock session, not one policy per vault. Lock on manual request, inactivity expiry, sign-out, or account change. Retire key handles, decrypted views, unsaved secret drafts, and pending extension fill or save requests. Reject stale operations before they expose secrets or publish new edits; a write already committed can remain. Check the deadline before servicing a secret operation, including after sleep or worker restart. Background sync and status checks do not extend it.
- In the Chrome extension, keep a resumable unlock capability and its deadline in trusted `chrome.storage.session`. Treat the capability as key material. Do not expose it to content scripts or persist it in durable storage. Do not retain the master password. Manual lock and other lock events clear the capability. A timed unlock resumes only before its deadline. **Browser session** lasts until Chrome ends the browser session, not until it stops the worker. On the web, keep the unlock in page memory and lock on reload. Lock notifications do not carry keys between tabs.
- Reuse the existing invite and protected vault key flow. The owner protects the same random vault key for each member's public key. No shared password or shared private identity key. An accepted share gives full read and write access to that vault. Do not offer a role choice in Password Manager or add a vault permission system to either sync path. Use the existing Storage contract for Resource access and existing device pairing for direct connections. Do not silently upgrade any existing read-only grant. Do not change Storage's generic grant contract for other Applications.
- Use one vault identity, one local Replica, and one encrypted history for both paths. Keep the Storage attachment when direct sync is available. Coordinate publication and retry through the existing SDK and SQL reconciliation seams. Use the same history validation for both paths. Changing paths must not create another Resource or Replica, lose an edit, or apply it twice. Neither transport receives passwords, vault keys, or decrypted items. Storage sync and direct sync can transfer encrypted history while Password Manager is locked.

## Testing Decisions

- Test at the public Password Manager interface. Extend the offline browser and Chrome extension acceptance suites for account unlock, vault switching, profile isolation, manual lock, and inactivity. Use two owned vaults and one accepted shared vault for the signed-in flow. Check local-only creation, offline unlock on a known device, and clean-profile restore. Verify that switching User identities cannot restore the other User's unlock.
- Stop the real Chromium extension worker. Verify that both browser-session mode and unexpired timed mode resume after worker restart. Verify that a timed session whose deadline passed while the worker was stopped cannot resume. Verify that manual lock and a full browser restart require the master password. Send a fill or secret request after lock to check that a stale response cannot disclose a secret.
- Extend the existing sharing, real-backend Storage sync, and direct-device tests. Use two signed-in Users with different master passwords. Share one vault, confirm both can edit it, and confirm the recipient cannot open an unshared vault. Block Storage sync for a paired exchange but keep signaling reachable. Verify that an edit reaches the peer directly, then reaches a third, server-only replica after Storage reconnects. Exercise the reverse path, make offline edits on both devices, and verify convergence without duplicate records. Transfer at least one update while the receiving vault is locked and check it after unlock.
- Test against the existing SDK and SQL public interfaces only where transport handoff or guarded publication needs a focused regression. Use existing replica and lost-receipt tests as prior art. Browser acceptance must exercise both paths on the same vault; separate direct and Storage tests do not prove handoff works.

## Out of Scope

- Password Manager roles, read-only sharing, folder permissions, or new sync authorization rules.
- Revocation, vault key rotation, remote erasure, and Signal-style group messaging protocols.
- Fully serverless invitations, a new peer discovery system, and new WAN, native, or extension sharing support claims.
- One credential for both OIDC sign-in and vault unlock, account recovery, and web unlock persistence across reloads.
- Automatic migration of development data or permission upgrades for existing grants.

## Further Notes

- Dependencies: existing User identity keypairs, protected vault keys, Storage Resource Grants, SDK peer transport, and guarded SQL replica publication.
- Advances [M2 and M3 of the product goal](../../docs/goal.md#milestones) and its shared-vault workflow. This is a target, not a support claim.
- Current evidence: [Password Manager](../../apps/password-manager/README.md) documents local vaults, Storage sharing, Room-bound direct sync, and worker-memory extension unlock. The [SDK transport](../../packages/sdk/direct-peer-transport.md) admits a connection but does not select the store or interpret history. The combined workflow is not implemented or qualified by those separate paths.

## Comments

Integration review follow-up: extension Storage sync is bound to one verified account per Chrome profile. Lock policy is device-local and scoped to the unlock identity. Shared replicas are scoped to the account and Resource. Storage and direct sync use one vault validator. Open extension pages can adopt a resumed unlock without accepting old worker requests.

Verified with the full Password Manager app suite (285 tests), Chromium offline unlock and worker restart, owned and shared dual-path acceptance, and real-Node extension sync. The account-rebinding denial and two-recipient replica allocation have focused browser coverage; there is no separate real-Node scenario for these two cases. The real-Node runs used an existing build of the unchanged backend. This changes the unreleased vault SQL format and shared replica naming without migrating earlier development data.
