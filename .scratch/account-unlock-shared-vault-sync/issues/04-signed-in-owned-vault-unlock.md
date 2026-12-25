# 04: Unlock owned vaults with the signed-in User identity

**What to build:** A signed-in User unlocks owned vaults with one master password, can explicitly link a local vault, and can restore the same vaults on a new browser profile. Sign-in and Password Manager unlock stay separate. See the [spec](../spec.md).

**Blocked by:** [01: Unlock multiple local vaults once](01-local-multi-vault-unlock.md).

**Status:** ready-for-agent
**Work status:** Resolved

- [x] Sign-in does not silently link an unlinked local vault. Explicit linking keeps the vault ID, vault key, and item history. An interrupted or failed link leaves the original local vault usable.
- [x] A User can create another owned vault under the same User identity and switch between owned vaults without another password prompt.
- [x] A clean browser profile restores the User identity and owned vaults through Storage and unlocks them with the existing master password. A pending or failed restore does not create a replacement identity.
- [x] On a known device, cached account vaults unlock offline without fresh sign-in. Sign-out or account switching clears the old unlock; another account cannot inherit it.
- [x] Changing the master password protects the same User identity keypair with the new password. It does not change the vault keys or item history.
- [x] Browser acceptance covers explicit linking, clean-profile restore, and account isolation. No master password or decrypted item is sent to the Sync Server.
