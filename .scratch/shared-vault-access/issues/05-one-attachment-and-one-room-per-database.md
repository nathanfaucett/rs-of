# 05: One sync attachment and one Room binding per database

Status: ready-for-agent

**What to build:** after sign-in, every local database gets its own Storage attachment: the identity database and every vault database, each with its own live sync status. Sign-out detaches every attachment and keeps every local database. The direct Room binding moves from profile level to database level: a Room binds one vault database, so a signed-in profile can bind a Room to one vault while the other vaults keep the server exchange. The identity database syncs to the User's own namespace, so a second device of the same User adopts the same identity and can unlock the same vaults.

**Blocked by:** 01 (User identity keypair), 03 (One local database per vault)

- [ ] The identity database and every vault database attach after sign-in, and the application reports one sync status per database name.
- [ ] Sign-out detaches every attachment and deletes nothing locally.
- [ ] A Room binds one vault database; binding a Room to one database does not stop the server exchange for the others.
- [ ] A second device of the same User signs in, adopts the synced identity, and unlocks the same vaults with the same password.
- [ ] The existing mocked-SDK suite covers the attachment lifecycle, per-database status, and detach-all.
- [ ] The device acceptance spec (Room creation, invite, pairing) still passes for a single-User profile.

## Notes

The wallet of attachments belongs to the application composition layer. The SDK gains no new per-profile state; the attach-by-Resource-ID option comes from the shared Storage Resource plan.
