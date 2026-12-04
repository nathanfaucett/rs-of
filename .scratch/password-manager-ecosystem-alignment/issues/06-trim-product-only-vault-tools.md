# 06: Remove product-only vault tools

Status: ready-for-agent

Work status: open

Parent: [M2 spec](../spec.md)

**What to build:** Keep the reference app focused on local encrypted CRUD, lock/unlock, and encrypted-file recovery. Remove the password generator and dictionary, Bitwarden JSON import and export, and TOTP. Leave removal of the extra persisted item kinds to the version change in ticket 07.

**Blocked by:** None (can start immediately).

## Acceptance checks

- [ ] The removed tools are no longer available in the UI or app workflows. Delete their unused dependencies, docs, tests, fixtures, and standalone checks. Remove the JSON-export check without removing the `test:offline` entry point or its offline coverage.
- [ ] Removing the import flow also removes its Web Lock. Delete the empty app architecture directory if it exists.
- [ ] Core encrypted secret and folder CRUD, lock/unlock, and encrypted-file backup and recovery still work. Do not bump the database name or make current `v1` records unreadable in this ticket.
- [ ] Run app checks and affected browser scenarios for retained behavior.

## Qualification limits

The current app includes the tools listed above. The reduced app has not been tested.
