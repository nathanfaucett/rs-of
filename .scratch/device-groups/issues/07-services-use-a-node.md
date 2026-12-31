# 07: Connect services to a Node

Status: needs-triage

Work status: open

Blocked by: 03

Spec: [One way to handle devices](../spec.md)

## What to build

IdP, Management, Device, and Storage run without local data. An operator configures the address of a Node, and all four use it.

## Acceptance checks

- [ ] The four services start with no data volume. Restarting or replacing them loses nothing.
- [ ] Signed-in browser sync of SQL and File System data works through Storage to a Node in another process.
- [ ] Storage still checks identity, ownership, and Resource Grants. The Node accepts connections from configured services only.
- [ ] Pointing the services to another Node with the same data works after a restart, without setup.
- [ ] `unified-server` runs the services and one Node in one process through the same interface.

## Scope and evidence

Needs a design first. IdP, Management, and Device can use remote SQL today. Storage opens files in its own process. SQL and KV remote interfaces do not carry history exchange, and the File System has no remote interface. Extend the owners in `db/` and `fs/`; do not add a second protocol in Storage. Measure browser sync before and after.

## Comments
