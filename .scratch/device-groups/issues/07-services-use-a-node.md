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

### Proposed service boundary

Give each service a configured Node endpoint and a pinned service identity. Node membership authorizes replication only. An authenticated service stream must also match a configured service key and its allowed database or resource namespace. Reject a wrong service, namespace or operation before opening a store. Keep the same dispatch and authorization checks for an in-process connection.

- IdP, Management and Device use the existing SQL client. IdP also uses a private KV client for encrypted key material. Only the deployment supplies the encryption secret.
- Storage resolves the signed-in actor, catalog entry and grant on each attach. Forward the resolved resource ID and allowed operation over the authenticated service connection. Never forward an arbitrary filesystem path or use a browser-supplied owner as authorization.
- Extend the SQL and KV owners with a remote history session. The Node holds the actual session, staged database, revision checks and durable publication receipt. Forward the existing bounded frames in order with backpressure. A disconnect cancels outstanding work. Resolve a lost receipt by operation ID before another publication.
- Extend the File System owner with remote metadata exchange and bounded content streams. Keep residency, content verification and cursors at the Node. Run the same grant checks for each content request as for metadata.
- Close affected streams on withdrawal of a grant or service key. Recheck before applying a staged write. A new service connection starts with no open handles. Never reconnect an outstanding write to another Node automatically.

Measure the existing browser tests first with a fixed data set. Repeat on the same host with a separate Node and with in-process dispatch. Record first restore and incremental sync time, bytes, peak memory, and the result of disconnecting before and after publication. Include a denied service key, revoked grant during transfer, missing content, and a restart against a second fully synchronized Node.

### Implementation and qualification plan

Use the private service identity to select a fixed set of stores before dispatch. IdP gets identity SQL and signing KV, Management gets policy SQL, Device gets group SQL, and Storage gets catalog and grant data plus authorized Resource sessions. Reject bare loopback HTTP for a separate Node even though the existing remote SQL configuration permits it. Bind in-process callers to the same permissions when constructing their service handles. A Node peer credential alone grants none of these permissions.

Keep the SQL history session on the Node. After a disconnect, use `publication_receipt` for a read-only lookup and `resolve_publication` on the original Node to settle a missing acknowledgement before retrying. Preserve the exact operation identity. Never infer that a timeout means the write did not commit. Use the KV history continuation for interrupted KV rounds. Adapt `offs` ordered frames and file sessions for metadata and revision-bound content, retaining their frame limits and cancellation behavior.

Capture the Logger browser suite's small-file restore and incremental content metrics before changing service dispatch. Run the same cases with both deployments, preserving corpus, browser version, and worker count. Exercise SQL restore with the Password Manager production restart case. Record separate service and Node peak memory for the split deployment. Keep measurements in temporary test artifacts and report any unavailable baseline explicitly.
