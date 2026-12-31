# 06: Keep signing keys in KV

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Spec: [One way to handle devices](../spec.md)

## What to build

The IdP reads and writes its signing keys in a KV database that it opens like its other data. It encrypts them with a secret from the services deployment. Rotation creates a new issuer key and deletes the old one at once.

## Acceptance checks

- [ ] The signing key belongs to the Installation. Its key name does not contain a Node ID.
- [ ] Two IdP processes with copies of the same databases return the same JWKS, and each accepts tokens from the other.
- [ ] Rotation removes the old key from KV and JWKS in one step from the caller's view. Tokens signed with it, including refresh tokens, then fail in every service without waiting for a cached key to expire.
- [ ] If rotation stops part way, a retry finishes it. The IdP never signs with a key that is not in JWKS.
- [ ] A copy of the database without the secret does not reveal a private key. Changed or swapped ciphertext is rejected.
- [ ] A missing or wrong secret stops the IdP with a clear error. It creates no key and changes no stored key.
- [ ] An operator can replace the secret without changing the issuer key or signing anyone out.
- [ ] If the active key is missing, the IdP reports that it is not ready and creates no key.
- [ ] The OS key store path and the `local_private_keys` and `local_signer` settings are deleted for the IdP.
- [ ] The UI says that rotation signs everyone out.

## Scope and evidence

Use an established authenticated encryption library. Setup creates the secret and tells the operator to back it up. Document recovery after a lost secret: a new issuer key, and everyone signs in again.

`local_private_keys` already uses KV (`idp-keys.redb`). Found by reading source on 2026-12-31: the issuer key signs every token. Users and Clients have key records, but no code outside tests creates their private keys.

## Comments
