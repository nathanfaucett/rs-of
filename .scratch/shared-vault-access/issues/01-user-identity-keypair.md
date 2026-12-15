# 01: User identity keypair with password-protected private key

Status: ready-for-agent
Work status: resolved

**What to build:** a User of the password-manager application gets one identity: an RSA-OAEP-2048 identity keypair whose private key is AES-256-GCM encrypted under a key derived from that User's password (PBKDF2-SHA-512, per-User salt). The identity record holds the salt, the public key, the encrypted private key, and the creation time. It lives in a User-level local database, with its own schema and history records, ready to sync to the User's own namespace. The User unlocks the identity with their password; a wrong password fails closed. A password change re-encrypts only the private key and touches nothing else. There is no vault in this ticket yet.

**Blocked by:** None (can start immediately)

- [x] The application creates one identity keypair per User on first use, with the private key encrypted under the password-derived key and additional data bound to the identity context.
- [x] The identity record validates on every open: salt length, algorithm name, iteration count, public key form, and encrypted private key form. No decryption happens during validation.
- [x] A wrong password fails closed with the standard wrong-password failure and no partial state.
- [x] A password change re-encrypts only the identity private key; no other key or record changes.
- [x] The identity database carries its own schema and history records, so a later ticket can attach it for synchronization without a layout change.
- [x] The browser test suite covers create, unlock, wrong password, tamper refusal, and password change through the public application surface.
- [x] A second identity is never created when one already exists on the device.

## Notes

The old vault envelope code still exists in this ticket. Ticket 02 deletes it. Do not add a second vault unlock path here.

## Comments

The local identity API is tested in Chromium with real SQL. No UI, vault unlock, backup, or synchronization path uses it yet. Existing vault data and backups need no migration.

Integration review confirmed the acceptance checklist is complete. Ticket 01 remains resolved based on the implementer's report: 27 focused Chromium tests passed, and the type check and focused Biome check passed. Integration did not rerun these checks.
