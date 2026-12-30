# 03. Unlock and share with the new identity keys

Status: ready-for-agent

Blocked by: [02](02-match-and-generate-in-rust.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User sets a master password, unlocks, and uses current Storage sharing with the new identity format.

## Acceptance checks

- [ ] Argon2id at 48 MiB, 3 passes, and 1 lane derives the key that protects the identity. Values outside accepted bounds fail before derivation.
- [ ] The identity has X25519 and Ed25519 keys. HPKE (RFC 9180) wraps vault keys and binds each one to its vault.
- [ ] Maintained cryptography crates supply every primitive. Fixed vectors pass on native and WASM builds.
- [ ] Setup, unlock, resume in the extension, master password change, account link, invite, and accept pass their existing suites.
- [ ] Lock and expiry erase key memory. A locked session cannot decrypt.
- [ ] An old development identity is refused without change. The README explains the encrypted export path.
- [ ] The replaced TypeScript and WebCrypto identity code is deleted.

## Scope and non-goals

Owns identity and vault key wrapping. No migration and no reader for the old format. Ticket 33 measures Argon2id in the iOS extension.

## Current evidence

Current code uses PBKDF2-SHA-512 and RSA-OAEP 2048.
