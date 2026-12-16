# 03: One local database per vault

Status: ready-for-agent
Work status: resolved

**What to build:** every vault lives in its own local SQL database. The database name is stable on the device and doubles as the Storage creation key for an owned vault. The database that today holds the vaults keeps its name and its creation key, so the owner's primary vault keeps its existing Resource. Every additional vault gets a vault-derived name that is also its creation key. The vault selector lists all vaults across local databases, once per vault identity, and a vault restored on a new device keeps its own local name. Deleting a vault removes only its own database. The developer reset script lists and removes the per-vault databases.

**Blocked by:** 02 (Vault key and protected key rows replace the account-key envelope)

- [x] Each vault, owned or joined, opens and closes inside its own local database; no database holds two vaults.
- [x] The vault selector lists every local vault once, by its synced vault identity, and the primary vault keeps the existing database name and creation key.
- [x] Deleting a vault removes only its own database and leaves every other vault untouched.
- [x] The sync journal names follow the database name, so two vaults never share a journal.
- [x] The developer reset script in the application README enumerates and removes the per-vault databases, journals, and merge candidates, and still stops when sync recovery is pending.
- [x] The existing offline and device acceptance specs still pass, because local vault use and direct Room sync do not change for a single User.

## Notes

Local database names are a local choice. The same vault can carry different local names on different devices; the selector must not show one vault twice.

Known regression carried to ticket 05: the direct Room acceptance test restores a vault on a second device. That device has no local identity record, so it cannot unwrap its protected key row. The Room exchange must carry the User identity database, and a Room must bind one vault database, so a second device of the same User adopts the identity. The same vault can carry different local names on different devices; the selector must not show one vault twice.
