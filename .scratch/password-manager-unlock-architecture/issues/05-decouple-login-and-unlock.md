# 05: Decouple Account Login from Local Vault Unlock

**What to build:**
Login via OIDC authenticates the user with the Sync Server and synchronizes encrypted vault data to the local device. Unlocking is a strictly local operation that occurs independently of network connectivity. Users can unlock their local vault when offline without re-authenticating with the identity provider.

**Blocked by:** 04-memory-wipe-on-lock

**Status:** ready-for-agent
**Work status:** resolved

- [x] Update the application state machine to track account authentication independently of vault unlock state.
- [x] Ensure background synchronization continues while the vault is locked (processing encrypted rows only).
- [x] Verify that a logged-in user can unlock their vault when network connectivity is disabled.
- [x] Verify that a logged-out user can unlock a local vault using the master password.
- [x] Ensure signing out detaches synchronization and locks the vault without deleting local encrypted data.
- [x] Add offline tests that simulate network disconnection during the unlock flow.
