# 02: Account Asymmetric RSA Key Pair Generation and Encryption

**What to build:**
When a user creates or unlocks their account vault, the system manages an asymmetric RSA key pair. The system generates a new RSA key pair if none exists. The public key is stored in exportable format. The private key is encrypted using the Account Encryption Key and stored in the local database. On unlock, the private key is decrypted into memory as a non-extractable `CryptoKey`.

**Blocked by:** 01-account-key-envelope

**Status:** ready-for-agent
**Work status:** resolved

- [x] Generate an RSA-OAEP key pair (2048-bit minimum, SHA-256 hash) when a new account vault is created.
- [x] Export and store the public key as a base64-encoded SPKI buffer.
- [x] Encrypt the PKCS#8 private key using the Account Encryption Key with AES-256-GCM.
- [x] Store the encrypted private key and nonce in the account key envelope.
- [x] Decrypt the private key into memory upon vault unlock using the Account Encryption Key.
- [x] Verify that the in-memory private key can decrypt payloads encrypted with the public key.
- [x] Verify that the private key is inaccessible when the vault is locked.
