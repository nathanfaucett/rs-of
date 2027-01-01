# 07: Connect services to a Node

Status: ready-for-agent

Work status: implemented

Blocked by: 03

Spec: [One way to handle devices](../spec.md)

## What to build

IdP, Management, Device, and Storage run without local data. An operator configures the address of a Node, and all four use it.

## Acceptance checks

- [x] The four services start with no data volume. Restarting or replacing them loses nothing.
- [x] Signed-in browser sync of SQL and File System data works through Storage to a Node in another process.
- [x] Storage still checks identity, ownership, and Resource Grants. The Node accepts connections from configured services only.
- [x] Pointing the services to another Node with the same data works after a restart, without setup.
- [x] `unified-server` runs the services and one Node in one process through the same interface.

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

### Transport decision

Checked against source on 2026-12-31. This settles the open design question.

- **Transport:** the gRPC stack that SQL and KV already use (`db/sql-server`, `db/kv-server`), with mutual TLS. The client certificate is the service identity. The Node maps each configured certificate to one service and its fixed stores. Iroh stays for Nodes only.
- **SQL and KV queries:** reuse `QueryService` and `KvService`. Each call names a store, and the Node checks it against the service before opening it.
- **Sync:** browser SQL and File System exchanges are already ordered binary frames on Storage's WebSocket. Add one bidirectional frame stream to the Node that carries those frames. Its first message holds the resource ID, the exchange kind, and the allowed read and write operations.
- **Storage's part:** authenticate the User, resolve the grant, open the stream, relay frames both ways, and close it when access is withdrawn or expires. It does not decode history or hold staging files.
- **Node's part:** run the existing `HistorySession` and `OrderedFrames` exchanges at the other end of that stream, and check the operations in the first message before each apply or read. A Node trusts Storage for the User decision and nothing else.
- **In one process:** `unified-server` implements the same stream interface over channels, with the same store and operation checks.

`services/db/src/remote.rs` accepts plaintext loopback today. Remove that for connections to a Node.

The browser baseline was stopped during its first build because other builds were using the host. No measurement exists yet. Take it from commit `cb12a103` on an idle host before comparing.

### Implementation

Done:

- A Node accepts services on one mutual TLS gRPC listener (`services.json`). It pins the exact certificate of each service. The first path segment of a request names the store, and the listener checks the store against the service.
- IdP, Management, Device and Storage have a `node` setting. With it they write nothing to disk. The signing secret comes from the configured `signing_secret` path and never reaches the Node.
- Device uses `NodeGroupClient` for the group on the Node. It asks Management for permission decisions over HTTP, like the IdP.
- `rewrap-signing-keys --config` replaces a signing secret, or recovers from a lost one, for an IdP that uses a Node.
- Storage authenticates the User and relays frames. It checks access again for each relayed frame, each step that the Node asks about, and every 5 seconds.
- `RemoteDatabaseConfig` with its plaintext loopback, and the `identity-database` and `device-database` binaries and images, are deleted. `config/separate` and `docker-compose.separate.yml` use one Node.
- `data-node` stops cleanly on SIGTERM, which is what `docker stop` sends.

Differences from the transport decision:

- Storage does not use `QueryService` or `KvService`. Creating or deleting a Resource must change the catalog and the Replica files together, and Storage needs no raw SQL on the catalog. It uses one `Resources` client with calls for the catalog, grants and files, and the frame stream for sync and SQL.
- SQL parsing and limits for the Storage SQL API run on the Node only.
- The IdP and Device evaluate permissions through Management over HTTP, because each service reaches only its own stores. The evaluator accepts plain HTTP on loopback, like the other service clients.
- A service with `node` does not run the setup ceremony. An Installation is set up without a Node and its files are copied to the Node. Setup over a remote SQL owner is deleted.

Also fixed:

- An IdP that served an existing data directory without the setup host opened a different namespace in `idp.redb` than setup writes, so it saw no accounts.
- An IdP that could not reach its Node answered a valid access token with 401. A browser then ended its session, and Storage stopped the sync. It answers 503 now.

### Sync that stopped after an outage

The browser stayed on "Needs attention" after a server came back. There were three causes:

1. Storage checks the User again during an open sync. It reported an unreachable IdP as "Unauthorized". The browser treats that as the end of its access and stops sync for good. Storage reports an outage as "backend unavailable" now.
2. After its 8 retries (about 50 seconds) the browser waited for a local edit, a focus event or an online event. The 60 second freshness check got an answer, saw the same remote revision, and did not send the edit that waited. It does now, for SQL and for the File System.
3. The IdP's 401 during a Node outage, as above.

The sync client also called every token failure an authorization error. It separates an outage from a rejection now.

`apps/password-manager/tests/separate-services.spec.ts` keeps one page open, makes an edit in each outage and expects the edit on the Node and "Synced", without a reload or a browser event. It failed with each of the three causes put back: 1 with the recheck fault, 2 with the old `sql-sync.ts`, and 3 before the IdP fix. Real denials still stop sync: a withdrawn grant and a rotated issuer key end an open sync in the cross-process test, and the client tests cover a rejected token.

### Other sync defects found in validation

- A large sync stalled: the relay did not read from the browser again after the Node accepted a frame, until the next 5 second access check. This branch caused it. `Event::Credit` wakes the relay now, and `ws_sql_exchanges_a_manifest_larger_than_one_frame` covers it.
- The Logger photo test counted on a receiver that was still applying an earlier sync. A freshness check skips a store that syncs, so the test passed or failed by about one second. Separate traces with the server of `c0353f363` and of this branch show the same client steps. The test now waits until the receiver caught up.
- The Password Manager share test failed in 3 of 5 runs before the merge of `a06d7e555`. Two runs missed the last uploads, and one page showed "Another SQL sync changed the publication journal". That commit, from main, fixes this error. One run failed at the start, because "Sign in" stayed disabled; its cause is not known. After the merge, the test passed each time.

### Acceptance evidence

| Check                                                     | Evidence                                                                                                                                                                                                                                |
| --------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No data volume, nothing lost                              | `services_on_a_node` runs each service as a process, asserts that no service wrote local state, and restarts them. A trial of `docker-compose.separate.yml` kept the data after `down` and `up`; only the Node has a data volume        |
| Browser sync through Storage to a Node in another process | SQL: `separate-services.spec.ts` in Chromium. SQL and File System: `services_on_a_node` with the browser wire frames                                                                                                                    |
| Identity, ownership, grants and configured services       | `services/data-node/tests/services/` and `services_on_a_node`. Wrong service, store and operation are denied, each with a positive control. A Node peer credential opens no service store, and a service certificate opens no peer sync |
| Another Node with the same data                           | `services_on_a_node` points the services to a second Node and restarts them without setup                                                                                                                                               |
| One process, same interface                               | `NodeGroupClient::local`, `Resources::local`, `a_node_in_this_process_applies_the_same_service_rule`, and the Unified composition test                                                                                                  |

The signing secret comes from a configured path. The cross-process test searches the Node directory for the old and the new secret and finds neither. After an issuer key rotation, old tokens fail at once at the IdP, Management, Device and Storage, and an open sync ends. Services ask the IdP about each token, so there is no saved JWKS.

### Validation

On the merge with `ef471d23d` (tickets 05 and 09, and main). Every command passed.

| Command                                                                             | Result                                                                                            |
| ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| `cargo fmt --all -- --check`                                                        | Passed                                                                                            |
| `cargo clippy --locked --workspace --all-targets -- -D warnings`                    | Passed                                                                                            |
| `just test-rust`                                                                    | 1,347 passed, 0 failed, 47 ignored. Includes `services_on_a_node`                                 |
| `cargo test --locked -p unified-server --features test-fixtures --test composition` | Passed                                                                                            |
| `pnpm frontend:prepare`, `just check-web`, `just openapi-check`                     | Passed                                                                                            |
| Package tests through `turbo run test`                                              | sync client 172, Storage client 49, UI 78, Password Manager 370, Logger 111, Management 64 passed |
| `pnpm --filter @ofsdk/sdk run test`                                                 | 316 and 48 passed                                                                                 |
| `pnpm --filter @ofsdk/logger run test:sync`                                         | 10 passed                                                                                         |
| `pnpm --filter @ofsdk/password-manager run test:sync`                               | 5 passed, including `separate-services`                                                           |
| `pnpm --filter @ofsdk/password-manager run test:extension-sync`                     | 1 passed                                                                                          |
| `pnpm --filter @ofsdk/password-manager run test:share`                              | 1 passed. Also 3 of 3 before the merge of 09                                                      |
| `pnpm --filter @ofsdk/logger run test:devices`                                      | 13 passed                                                                                         |
| `pnpm --filter @ofsdk/management run test:controls`                                 | 2 passed                                                                                          |

Not run: CRAP and coverage (CI runs them), the SQL, KV, File System and Net parts of `just test-browser`, and the app and image builds.

### Measurement

`measure-browser-sync.sh`, three runs each, on an idle host. "Before" is `ef471d23d`, not `cb12a103`, so that only this branch differs. Times are medians in milliseconds, with the range.

| Case                     | Before                    | After                     |
| ------------------------ | ------------------------- | ------------------------- |
| Upload 256 small files   | 22,899 (22,630 to 23,318) | 24,329 (23,148 to 25,394) |
| Restore 256 small files  | 26,419 (26,274 to 26,474) | 26,787 (26,070 to 28,791) |
| Retry after a disconnect | 20,569 (20,552 to 20,607) | 20,773 (20,627 to 22,582) |
| Restore 64 files         | 5,580 (5,502 to 5,750)    | 5,848 (5,448 to 6,328)    |
| Sync one changed file    | 525 (524 to 534)          | 588 (547 to 651)          |

Bytes, rounds and sessions are equal. The medians are 1 to 12 percent higher, and the runs after the change vary more. The one-file and upload cases are probably a real cost of the added relay. Three runs cannot prove it for the other cases.

### Limits

- The measurement covers `unified-server`, where the Node is in the same process. Browser sync time and memory with a separate Node are not measured.
- File System sync against a separate Node is tested at the wire level, not in a real browser. Management against a separate Node and a browser through a second joined Node are not tested in a browser.
- In `unified-server`, IdP and Management still share one local SQL client.
- `/health` of a service does not report whether its Node answers.
- A page that is first opened during an outage of more than about 50 seconds waits for a focus event, an online event or an edit.
- A change that another device publishes while a page applies an earlier sync arrives at the next check, up to 60 seconds after that sync ends.
- Data of existing Resources in a Storage data directory is not moved to a separate Node.
- The Compose trial used images with host-built debug binaries, not the release images of the repository `Dockerfile`.

### From 04

- The Device service drives `data_node::NodeGroup` in its own process. It is the interface that needs a remote form: list, invite, confirm, rename, set rule, remove and the services' own Node.
- 04 deleted the Password Manager `native-vault` browser tests and `tests/system/unified-join.mjs`, because they set up a second server with Join. Browser qualification through a second Node is open and belongs here.
- Only `unified-server` and `device-server` create a Node for the services. They keep it in the Node data directory and in `<data_dir>/node`.

### From 05

- `StorageReplicationRuntime::start` takes the `NodeGroup` and the two stores. `LocalReplicationAuthorizer`, `DeviceClient`, `ExchangeTracker`, `set_policy_changes` and `start_group_sync` are deleted. `start_sync` takes `hold_files`.
- `build_shared_http_runtime_with_group` replaces `build_shared_http_runtime_with_server`. `RouterState` has no Device client and no Node group.
- 05 deleted `database_sync_capacity.rs`, `storage_replication_selection.rs` and `storage_selection.rs`, because they set up replication with Selections. Real Nodes now cover the behaviour that remains, in `services/data-node/tests/device_service/resources.rs`: a KV store and a SQL store larger than one sync session, a refused SQL row over its limit next to healthy Resources, a restart during replication, and deletions while a Node is offline.
