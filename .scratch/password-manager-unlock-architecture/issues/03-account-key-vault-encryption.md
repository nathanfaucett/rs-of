# 03: Vault Item and Folder Encryption Using Account Encryption Key

**What to build:**
All vault items, folders, and settings are encrypted using the central Account Encryption Key instead of a key derived directly from the master password. When the user performs CRUD operations on their unlocked vault, the system encrypts and decrypts data using the in-memory Account Encryption Key.

**Blocked by:** 01-account-key-envelope

**Status:** ready-for-agent
**Work status:** resolved

- [x] Refactor vault read paths to decrypt secrets and folders using the central Account Encryption Key.
- [x] Refactor vault write paths to encrypt secrets, folders, and lock settings using the central Account Encryption Key.
- [x] Ensure the Account Encryption Key is used consistently across item snapshots and mutations.
- [x] Maintain AES-256-GCM authenticated encryption with random 12-byte nonces for each record.
- [x] Verify that secrets created in one session can be read and decrypted after a lock/unlock cycle.
- [x] Verify that existing CRUD tests pass with the new key hierarchy.
