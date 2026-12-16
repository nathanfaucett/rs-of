# 05: One sync attachment and one Room binding per database

Status: ready-for-agent
Work status: resolved

**What to build:** after sign-in, every local database gets its own Storage attachment: the identity database and every vault database, each with its own live sync status. Sign-out detaches every attachment and keeps every local database. The direct Room binding moves from profile level to database level: a Room binds one vault database, so a signed-in profile can bind a Room to one vault while the other vaults keep the server exchange. The identity database syncs to the User's own namespace, so a second device of the same User adopts the same identity and can unlock the same vaults.

**Blocked by:** 01 (User identity keypair), 03 (One local database per vault)

- [x] The identity database and every vault database attach after sign-in, and the application reports one sync status per database name.
- [x] Sign-out detaches every attachment and deletes nothing locally.
- [x] A Room binds one vault database; binding a Room to one database does not stop the server exchange for the others.
- [x] A second device of the same User signs in, adopts the synced identity, and unlocks the same vaults with the same password.
- [x] The existing mocked-SDK suite covers the attachment lifecycle, per-database status, and detach-all.
- [x] The device acceptance spec (Room creation, invite, pairing) still passes for a single-User profile.

## Notes

The wallet of attachments belongs to the application composition layer. The SDK gains no new per-profile state; the attach-by-Resource-ID option comes from the shared Storage Resource plan.

The app binds the active vault database to the Room (or the primary database when no vault is open). A mocked SDK test verifies that only the bound database detaches from Storage. The local Chromium share and sync suites restore the original identity and vault on a clean profile signed in as the same User.

All 12 local Chromium Device tests passed. A Room created while signed out for an owned vault can bootstrap the password-encrypted local identity after mutual Device approval. The identity stays outside the vault and does not replace a retained identity. Shared vaults and signed-in User identities still use Storage for identity restore. The clean Room-only profile unlocked the restored vault and merged offline edits in both directions.

The Room binding now requires a local database name. There is no migration from the unreleased profile-wide binding. The SQL history and Storage wire formats did not change.
