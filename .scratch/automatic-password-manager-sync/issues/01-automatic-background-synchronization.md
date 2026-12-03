# 01: Automatic background synchronization

**What to build:** A User signs in and Password Manager automatically establishes the correct remote relationship and starts encrypted pull/push synchronization. A populated local database uploads, a pristine browser restores, and independent local and remote histories merge without synchronization commands. The selector returns to vault selection and creation. Live sync status appears in desktop and mobile navigation. Password Manager remains unaware of Devices, Management, Selection, and Resource IDs.

**Blocked by:** None (can start immediately).

Status: ready-for-agent

Work status: resolved

## Acceptance checks

- [ ] Sign-in performs guarded first upload without administrative Selection setup or a connection review.
- [ ] Local commits automatically update remote ciphertext through the public Storage transport.
- [ ] Remote ciphertext contains neither plaintext vault secrets nor the master password.
- [ ] Sign-in on a pristine browser automatically restores remote vaults for unlock with their existing passwords.
- [ ] Sign-in with independent local and remote histories automatically validates and merges all vaults and deletion history.
- [ ] Guarded destination-history, exact-revision, validation, and publication checks remain active; automation removes clicks, not safety checks.
- [ ] Established exchange starts automatically and pulls/pushes through the existing synchronization SDK.
- [ ] Manual connection, discovery, review, approval, attachment, detachment, and manual-sync controls are absent.
- [ ] Sync status is visible and accessible in expanded, collapsed, and mobile navigation, and absent from the vault filter area.
- [ ] Browser WebSocket authorization checks User/Application namespace, Storage capability, direction actions, token validity, expiration, and later rechecks without Device Selection queries.
- [ ] Password Manager requires no Device URL, Device identity, Management permission, or administrative token for synchronization.
- [ ] Native Device-to-Device replication retains its Device approval and Selection behavior.
- [ ] Real-backend Chromium tests prove first upload, a later remote update, fresh-browser restore, and independent-history merge through sign-in and ordinary vault UI behavior.
- [ ] Current application and Storage guidance describes the new behavior and contains no parallel manual workflow.

## Scope and non-goals

Use the existing public SDK and real-backend browser seams. Keep local-only vault use and encrypted-file backup restoration. Do not add transports, history formats, compatibility branches, metadata versions, migrations, continuous remote delivery claims, or unrelated vault features.

## Dependencies

The existing guarded upload, restore, merge, established-sync, and publication operations remain the synchronization primitives. Management, Device, and Storage continue to own setup and placement outside Password Manager.

## Current evidence and qualification limits

The current manual first-upload path can stop at Device Selection authorization before exchange. Catalog lookup, Resource registration, attach, SDK unit tests, and authorization failures are not evidence of completed browser synchronization. This ticket requires real remote ciphertext and subsequent update evidence.

## Comments

- Approved as the first of two tracer-bullet tickets.
