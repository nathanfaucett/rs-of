# 02: Vault key and protected key rows replace the account-key envelope

Status: ready-for-agent
Work status: resolved

**What to build:** a vault is created and unlocked through the new key hierarchy. Vault creation generates one random vault key, RSA-encrypts it to the owner's identity public key with the vault context prefixed, and stores the result as a protected key row next to the public vault metadata. All secret, folder, and lock-setting rows are encrypted with the vault key, as today. Unlock runs the full chain: password, derived key, identity private key, trial decrypt of the protected key rows, vault key. The owner's own password unlocks the vault, exactly as today, with no change the User can see. The old account-key envelope, the authentication proof, the per-vault keypair, and the public-key self-check are deleted in this ticket.

**Blocked by:** 01 (User identity keypair with password-protected private key)

- [x] Vault creation writes a protected key row (RSA-wrapped vault key, context-prefixed) and the public vault metadata; rows encrypt with the vault key.
- [x] Unlock selects the User's protected key row by trial decrypt; a wrong password fails closed; a row from another vault context fails closed.
- [x] Lock and unlock cycles keep working, and the inactivity lock still clears the decrypted view.
- [x] The account-key envelope, the authentication proof, the per-vault asymmetric keypair, and the self-check are deleted, together with their tests.
- [x] All format version constants and the tests that reject old formats are removed; there is one current format.
- [x] A local vault in the old format is refused with a clear reset message; the data is not migrated and not rewritten.
- [x] The browser test suites for the vault model, startup, and account key are rewritten for the new hierarchy and pass.

## Notes

This ticket lands in the current single-database layout. Ticket 03 moves vaults to one database each.

Known regression for ticket 05: the direct Room acceptance test restores a vault on a second device. That device has no local identity record, so it cannot unwrap its protected key row. The Room exchange must carry the User identity database so a second device of the same User adopts the identity, as the spec requires.

Backup stays unavailable in this ticket. The `folders` and `initial-merge` suites drop their backup-based assertions, and ticket 04 restores that coverage with the identity and protected key in the exported file.
