# 06: Encrypted Backup Export and Restore with Key Envelope

**What to build:**
Users can export an encrypted backup file containing their wrapped Account Encryption Key, asymmetric RSA key pair, and encrypted vault items. Users can restore this backup in another browser profile and unlock it using their original master password.

**Blocked by:** 04-memory-wipe-on-lock

**Status:** ready-for-agent
**Work status:** resolved

- [x] Include the key derivation parameters and wrapped Account Encryption Key in the backup format.
- [x] Include the public key and encrypted private key in the backup format.
- [x] Include encrypted vault items, folders, and lock settings in the backup payload.
- [x] Validate the backup file structure and schema version before writing to the database.
- [x] Verify that a restored vault can be unlocked using the correct master password.
- [x] Verify that restored RSA private keys decrypt payloads encrypted with the original public key.
- [x] Ensure restore does not overwrite existing vaults on the device.
