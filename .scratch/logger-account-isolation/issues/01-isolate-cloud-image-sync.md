# 01: Isolate Logger image sync between accounts

Status: needs-triage

Work status: resolved

## User outcome

Signing in to a different Sync Server account in the same browser must not send the previous account's images to that account.

## Scope

Logger currently reuses one browser image filesystem when it attaches to a new account's Storage. Define which local images the new account may sync. Preserve local editing and make account changes clear to the user.

## Acceptance checks

- [x] Use two accounts in one browser profile against a real Node. Sync a photo with account A, then sign in with account B. Verify account B cannot receive account A's photo.
- [x] Sign back in with account A and verify that its photo remains available.
- [x] Verify local editing before sign-in and while signed out.

## Dependencies

None. Advances [M4](../../../docs/goal.md#m4--additional-resource-and-client-support).

## Comments

The real Node Chromium test verified both accounts in one browser profile, Account B restore in a clean profile, and Account A photo retention after signing back in. The test also verified that the edit made while signed out synced only to Account A.
