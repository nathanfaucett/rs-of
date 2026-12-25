# 05: Open full-access shares in the same unlock session

**What to build:** A vault owner shares one vault with another User. The recipient accepts it, then opens and edits it alongside owned vaults using their current unlock and their own master password. See the [spec](../spec.md).

**Blocked by:** [04: Unlock owned vaults with the signed-in User identity](04-signed-in-owned-vault-unlock.md).

**Status:** ready-for-agent
**Work status:** Resolved

- [x] The existing invite flow creates a full-access share. Password Manager offers no role picker for new shares and does not silently upgrade existing read-only grants. The generic Storage grant contract stays unchanged.
- [x] The protected vault key opens with the recipient's User identity keypair. The recipient does not use the owner's password or private identity key.
- [x] The recipient accepts the share while unlocked and switches between the shared vault and owned vaults without another password prompt. Both Users can edit the shared vault and see the other's changes through Storage.
- [x] Accepting the share does not give the recipient access to another vault owned by the same User. Lock closes the shared vault as well as the recipient's owned vaults.
- [x] The sharing acceptance test uses two distinct Users with different master passwords and verifies sharing, editing, and isolation through the public app flow.
