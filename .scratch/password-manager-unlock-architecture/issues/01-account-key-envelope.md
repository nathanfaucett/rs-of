# 01: Account Encryption Key Derivation and Envelope Persistence

**What to build:**
Users can create a new vault using a master password. The system generates a cryptographically random AES-256-GCM Account Encryption Key. It derives a Key Wrapping Key from the master password using PBKDF2-SHA-512. The system encrypts (wraps) the Account Encryption Key with the Key Wrapping Key. It stores the wrapped key envelope, salt, and key derivation parameters in the local database.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Create a cryptographically random 256-bit Account Encryption Key on vault creation.
- [ ] Derive a 256-bit Key Wrapping Key using PBKDF2-SHA-512 with 600,000 iterations and a random 16-byte salt.
- [ ] Wrap the Account Encryption Key using AES-256-GCM with a random 12-byte nonce.
- [ ] Store the key envelope in the local database `vaults` table or dedicated `account_keys` table.
- [ ] Verify that unlocking with the correct password decrypts the Account Encryption Key into a non-extractable `CryptoKey`.
- [ ] Verify that unlocking with an incorrect password fails cleanly and leaves stored envelopes intact.
- [ ] Update database schema validation to accept the new envelope metadata.
