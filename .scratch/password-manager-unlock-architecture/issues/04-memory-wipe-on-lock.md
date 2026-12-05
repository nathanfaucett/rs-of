# 04: Memory Clearing and Lock State Enforcement

**What to build:**
When the user manually locks the vault or an inactivity timer expires, the application clears all decrypted keys and plaintext data from memory. It transitions the state machine to a locked state. Any attempt to read or write vault items while locked fails immediately.

**Blocked by:** 02-account-asymmetric-key-pair, 03-account-key-vault-encryption

**Status:** ready-for-agent
**Work status:** resolved

- [x] Stop inactivity timers and close active database clients when the lock triggers.
- [x] Set the in-memory Account Encryption Key reference to `undefined`.
- [x] Set the in-memory RSA private key reference to `undefined`.
- [x] Clear item and folder snapshot caches.
- [x] Notify UI listeners to discard rendered and draft secrets.
- [x] Transition the router to the locked vault selector or unlock prompt.
- [x] Verify that read and write methods throw a "Vault is locked" error after the lock completes.

**Memory note:** Close drops key and plaintext references. JavaScript garbage collection does not guarantee byte zeroization.
