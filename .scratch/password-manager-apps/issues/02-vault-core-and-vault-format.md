# 02. Build `vault-core` and the vault format

Status: ready-for-agent

Blocked by: [01](01-product-scope-and-threat-model.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Add one Rust crate that every client uses to derive keys, encrypt and validate rows, match sites, and generate passwords. Implement the format from the spec table.

## Acceptance checks

- [ ] `vault-core` lives under `apps/password-manager/`, follows the `no_std` default, does no I/O, and builds for Linux, macOS, Windows, Android, iOS, and `wasm32-unknown-unknown`.
- [ ] It uses maintained cryptography crates for Argon2id, HPKE, X25519, Ed25519, and AES-GCM. It contains no custom primitive.
- [ ] Argon2id parameters are stored with the identity. Values outside the accepted bounds fail before key derivation starts.
- [ ] A row moved to a different vault, table, row ID, or key epoch fails to decrypt.
- [ ] The vault name is encrypted. A test reads the stored rows and finds no vault name, item name, folder name, or URL.
- [ ] Item schemas, URL match rules, and generator rules give the same results as the existing TypeScript tests. Those cases become shared fixtures.
- [ ] Fixed vectors cover each derivation, wrap, and row operation. Native and WASM builds pass the same vectors.
- [ ] Fuzz tests cover each parser of untrusted input. Malformed input returns an error and does not panic.
- [ ] Keys and decrypted buffers are zeroized on drop. `Debug` output does not contain secrets.
- [ ] A measurement on a physical iPhone confirms that the Argon2id parameters fit the AutoFill memory budget. If no device is available, the ticket records this as open and ticket 14 owns it.

## Scope and non-goals

Owns format, cryptography, schemas, matching, and generation. It does not own storage, sessions, sync, or UI. No migration and no reader for the old format. The format can change again before the first release.

## Current evidence

Current code uses PBKDF2-SHA-512 and RSA-OAEP 2048 in `user-identity.ts` and `storage/crypto.ts`. `encrypted-vault.ts` encrypts rows without associated data. Vault names are plaintext.
