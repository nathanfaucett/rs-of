# Storage synchronization

Storage has native and WebSocket synchronization code. Focused tests cover Storage-owned SQL, KV, and filesystem Selection; connected-peer SQL/KV replication; and local filesystem namespace, deselection, and Residency boundaries. This is not a broad end-to-end pass claim. Connected-peer filesystem metadata exchange has focused Storage/runtime acceptance coverage; broader filesystem synchronization, offline convergence, and complete revocation are not qualified here.

## Current source behavior

### Native DATA replication

The native Storage runtime reacts to trusted policy, catalog, Selection, and peer-inventory changes. On restart, it rebuilds authorized work from persisted Selections and catalogs. Fresh exchanges recover missing owner history. Storage records acknowledged Tombstone deliveries in the Node control store. See the [native replication lifecycle](../../storage-server/REPLICATION.md#restart-and-delivery). SQL, KV, and filesystems use separate Resource identities. Native filesystem stream protocol v5 carries filesystem metadata v3 (checked KV history v4) along with live Resource catalog records and the existing content RPCs. Old native stream versions are rejected. Each native filesystem metadata round has a 120-second deadline. The initiator starts the clock when it begins a round. The responder starts it on receipt of the first frame. On expiry, Storage cancels pending work and closes the stream after any admitted mutation finishes. A new stream reconciles retained changes. Storage supplies authorization and transport; it does not copy database files, mount the Device Replica root, or expose disk paths in synchronization or catalog contracts.

- The SQL `Database` stages native and WebSocket history exchange, delivery, and publication beside the opened Replica under the original Device-configured root. Device Replica roots require Unix directory identity. Dedicated SQL synchronization requires Linux and `O_TMPFILE` support on the Replica filesystem. A staging error fails the exchange without a fallback. Browser and in-memory SQL use bounded memory. See [database staging](../../../db/design.md#apply-authorization-and-staging) for native filesystem requirements and cleanup.
- KV exchanges its own history, including generations and deletions, without SQL staging or an external file spool.
- Filesystem sessions synchronize metadata. `offs` stages incoming Content Revisions within the owning filesystem Replica and publishes complete revisions there.

Staging is transient work, not a Resource or a second Replica. Storage creates no shared staging directory and does not place Resource content in the Node control store.

Each Resource replicates on its own worker. If one SQL or KV Resource exceeds frame or session limits, it stays `local` on the source Node. On the destination Node, it stays `pending` if it has not yet replicated the Resource, or `local` if it already holds prior data. Other Resources continue to synchronize. The native replication worker retries limit errors with jittered exponential backoff capped at 30 seconds until data changes or Selection is removed. Local reads and writes continue to work on the oversized Resource, and replacing a deleted oversized KV key with a new generation lets it synchronize again. See [bound SQL and KV cost and capacity](../../../db/design.md#bound-sql-and-kv-cost-and-capacity).

Policy invalidation fences both directions. Execution checks protect later reads, sends, receives, and applies on existing connections. See [native replication lifecycle](../../storage-server/REPLICATION.md).

The Device API does not manage Resource Selection. Storage owns SQL, KV, and filesystem Selection and checks the exact User/Application/Resource-kind/Resource-ID tuple plus Management and Device policy. The current Device contract does not define native Resource placement. Management authorization does not grant Resource access, and Device approval does not select a Resource.

The native policy response lists only Resources selected for the requesting Device and peer Selections for those exact Resource tuples. A Selection in this response does not confirm that a Replica exists or grant application access.

### Remote File System session Residency

After the applicable access checks, Storage allows metadata exchange, directory open, and directory scan on Full and Passthrough paths. File open, read, and write require Full Residency. Storage checks each operation, so demotion stops later content operations but does not prevent a peer from closing an admitted handle. The filesystem independently rejects local Passthrough writes. On reopen, Storage restores the retained Residency rule. A Full Replica can reopen for metadata synchronization while file bytes are still absent. Explicit promotion to Full still checks content availability. Explicit authorized fetch can publish a verified current Content Revision on a Passthrough Replica without granting remote read or write access to that content or changing Residency. Transport mode restrictions, namespace, Device approval, local-copy, and exact Selection checks are independent of this rule. No wire or persisted format changed.

### WebSocket File System synchronization

The browser File System binding reuses the existing `offs` framed exchanges. Downloads require `read`. Metadata exchanges and uploads require both `read` and `write`: an upload can disclose the current server revision to the client. Storage checks the `storage:filesystems` token and the owner or member access at admission and during each exchange. The socket uses the live File System Resource in the owner’s namespace. Ordered filesystem metadata protocol v3 wraps checked KV history v4 and uses Storage’s KV frame and batch limits. It rejects older ordered metadata protocols. Separate revision-bound read-only sessions transfer file bytes. Metadata completion does not indicate local content availability. Storage acknowledges metadata and uploads after publication. The browser acknowledges downloads after local publication. Both receivers check the Content Revision digest before publication; Storage closes an upload with WebSocket code 1007 on a digest mismatch. See the [Storage OpenAPI contract](../../../openapi/storage.json).

The signed-in browser attachment exchanges metadata first. The File System owner
uses its committed change log to select current Content Revisions for transfer.
The first attachment, explicit verification, a gap in the change log, or an
interrupted metadata exchange requires a full metadata snapshot. Full rounds
transfer in batches of up to four sessions. The sessions in a batch share one
in-flight token exchange. Storage checks authorization for each socket and
keeps separate revision checks and acknowledgments for each file.
Each session streams bounded frames. A steady round with no changed entries
opens no content sockets. Storage sends a binary frame containing the UTF-8
UUID checkpoint after metadata publication. It is single-use and scoped to the
same subject and Replica. A missing, evicted, or consumed checkpoint falls
back to full metadata reconciliation. The browser retains a received checkpoint
across a content-transfer failure and discards it if metadata exchange fails.
The browser acknowledges its local content cursor only after transfers succeed.
Storage sends binary byte 0 after upload publication or confirmation that the
current revision is already local. The browser sends binary byte 0 after local
download publication.

This is not the remote file operation socket and does not require Device Selection. Logger's real-Node Chromium checks cover clean restore, offline additions, and a photo corpus larger than 100 MiB. They do not qualify native File System replication, background delivery, or other browsers.

### WebSocket SQL synchronization

Storage maps SQL WebSocket intents to the SQL history session. Storage retains
Resource authorization and checks it before acknowledging attachment, during
exchange, and at the guarded write. SQL owns staging and receipts; Storage sends
the existing acknowledgment only after SQL reports success. Storage starts the
WebSocket close handshake after its final response so the peer can receive it.

The `sync` feature mounts a binary WebSocket route for Storage SQL synchronization. Its v1 framing carries a Hello/Attach handshake and opaque SQL v10 messages with Postcard encoding and CRC32 integrity checks. The Hello carries `protocol_version` 2 and must list the `OfdbSqlV10` protocol. Storage rejects a different version or a list without that protocol with `Abort(UnsupportedProtocol)` (reason tag 7). No older peer is accepted.

WebSocket SQL synchronization requires a User bearer access token with audience and resource `storage:sync`. Ordinary Bidirectional attach and FirstUpload require one Storage authorization detail with both `read` and `write`. Ordinary Pull and RevisionedPull require `read` only. ComparePublish, CheckPublication, and ResolvePublication also require both actions. Storage resolves the SQL Resource in the token’s Application and opens the owner’s Replica. The owner and read-write members can use Bidirectional if the token permits both actions. Read-only members can use Pull only; Push and Bidirectional requests from them return `Unauthorized`. A non-member receives the same abort as for an unknown Resource. Storage rechecks the token and Resource access during the exchange, so a learned grant revocation or Resource tombstone stops later work at the next check. It does not run KV or filesystem synchronization over this endpoint.

Attach and backend session IDs are generated for the session. They are not durable local database identities. Attachment alone does not prove exchange completion, durable replica identity, or backup.

A caller that needs first-upload admission must send `FirstUpload(AttachRequest)` (Postcard variant 7) instead of the ordinary `AttachRequest` after the v1 Hello. It uses the same request fields, Bidirectional direction, Resource checks, and `AttachResponse`. This does not change the v1 frame header, CRC, or SQL v10 `OwnerMessage` payloads. An ordinary attach keeps its established-replica behavior. Do not fall back to it if first upload fails or the server does not support the intent.

First upload accepts only a destination with no retained history; dropped schemas count as history. The SQL responder exchanges with a private empty database, not the live Resource. Publish rechecks the destination and installs the staged history in one database transaction. It rechecks authorization under the actual native writer lock just before commit. The final check verifies current IdP authority using only cached service credentials; it does not query Device Selection. The Storage native peer authorizer separately resolves current Device identity and exact SQL or KV Selection on both peers. The owner also rechecks the original Replica location. Revocation, expiry, a 30-second authorization deadline, or loss of the Replica location rolls back publish and returns `Abort(Unauthorized)`. The server sends `FirstUploadPublished` (Postcard variant 8) only after commit. It carries an optional SQL watermark: the value after the publish, present only if no other write advanced the Resource. Neither `AttachResponse` nor SQL v10 completion confirms publish. `Abort(DestinationHasHistory)` (Postcard bytes `04 04`) means the destination already had history at admission or at publish. A transaction conflict or other failure can also abort without publishing.

Retry on the same Resource with the same intent if the connection fails before publish. If the commit may have succeeded but the receipt was lost, another first upload fails closed when it finds that history. This protocol cannot distinguish a prior successful upload from independent history. Do not infer an established binding from this rejection.

For a remote-only restore, use ordinary v1 `AttachRequest` with direction `Pull` (tag 1). This direction needs only `read` on `storage:sync`; all namespace and token checks still apply. Pull requires a live Resource and an existing SQL Replica. It can open the Replica after restart without provisioning or changing SQL history. Redb can update the file header when it opens a cold Replica. The responder captures one bounded read-only history snapshot in private memory and sends it through owner-managed stages; writes committed during delivery do not change that snapshot. Admission can renew service credentials. Later checks use cached credentials and verify current token authority. Storage serves SQL v10 history but rejects incoming history in both the main and recovery phases. No wire tags or frame formats changed. Older servers that do not grant `Pull` cannot restore; the browser does not fall back to bidirectional sync.

For consent-based reconciliation, `RevisionedPull` (variant 9) uses the same pinned read-only exchange and requires the Pull direction. The request can carry a change watermark from an earlier reply. Storage then compares only the rows that changed after it. Storage keeps watermarks in memory: an unknown watermark causes a full compare. After SQL v10 completes, Storage sends `SnapshotRevision` (10), a 32-byte SHA-256 revision of the exported catalog and row history, including tombstones. It is not a hash of the visible rows or a database-wide counter. The reply also carries an optional watermark. The revision, the watermark, and the delivered history come from the same read snapshot.

`ComparePublish` (11) takes the attach request and a publication tuple: operation UUID, expected remote revision, and candidate revision. It requires both Storage actions and the exact current namespace. The direction field must be Bidirectional for authorization; only a private, initially empty stage participates in SQL v10. Storage does not exchange with the live Resource. The stage is a delta: the publisher sends the catalog and the rows that differ from the expected revision. On publish Storage compares the current history with the expected revision and verifies that merging the delta produces exactly the candidate revision. It loads only the changed rows. An authorized compare with a new UUID can record a receipt without changing SQL history when the candidate and current revisions already match. The native writer transaction applies history, stores an operation receipt, and uses the same final read-only authorization check as first upload. `ComparePublished` (12) repeats the tuple, with the same optional watermark, only after durable commit. The SQL v10 session and the exported snapshots use the 64 MiB history payload limit; that limit does not bound decoded memory. The 120-second WebSocket session deadline includes the handshake, exchange, and reply. If the deadline closes the connection without a receipt, the publication outcome stays unknown until an exact receipt or durable resolution confirms it.

When the result is uncertain, use `CheckPublication` (13) with the exact same tuple on the same Resource. The authorized reply is `PublicationStatus` (14), a boolean; no SQL owner payloads are exchanged. `true` confirms that operation committed, even if later writes changed the Resource. `false` means no matching publication receipt was visible: the operation may still be in flight, or it may already be canceled. The check does not cancel it or distinguish those cases. An operation UUID used with different revisions is rejected. A duplicate compare request fails closed; it does not rerun the publish. `Abort(DestinationChanged)` and `Abort(PublicationAlreadyUsed)` have reason tags 5 and 6. Do not infer a publish from current Resource contents, a transport error, or SQL v10 completion.

Use `ResolvePublication` (15) with the same attach fields and tuple to stop an uncertain operation. Storage requires current read and write actions for the exact existing Resource namespace. No SQL owner payloads are exchanged. `PublicationResolved` (16) returns `true` if publish won, or `false` only after durable cancellation. Cancellation and compare publish use the same receipt key and guarded writer commit. A delayed compare cannot publish after cancellation. Repeating resolution with the same tuple returns the same outcome; changed revisions under that UUID are rejected. No terminal outcome is implied by an abort or a missing response.

Publication and cancellation receipts are Resource-local opaque SQL storage, not SQL tables exposed to queries or data exported by history sync. They persist with the physical copy. Each copy keeps the 1024 newest operation IDs (UUIDv7 order) and evicts older ones, so an evicted operation reads as unknown. Receipt lookup and resolution can reopen a cold Replica without registering it. Resolution does not change SQL history. Existing publication receipts and wire tags are unchanged, and no migration is needed. Update Storage to use resolution; clients do not fall back to receipt lookup or ordinary sync.

The SDK checks SQL Resource watermarks in batches once per minute per visible browser session. It also checks on reconnect and foreground return. If a transient exchange failure exhausts its retries, the next reconnect or foreground return retries the exchange even when the remote watermark has not changed. Storage requires database read authorization and checks access to each requested Resource. Each watermark uses the existing native commit signal and changes when the server reopens a copy. Checks read no SQL history. The SDK stores the watermark that Storage returns with a publication, so a local upload does not schedule a second exchange. If Storage returns none, the SDK keeps the watermark observed before the exchange, so writes during the exchange cannot be missed. Only local client commits wake an upload; rows applied by sync and local metadata writes do not.

The generated Rust Storage API client contains the HTTP APIs and models. TypeScript packages contain a raw WebSocket session and SQL owner adapter code. Their presence does not qualify every browser application flow.

### WebSocket filesystem synchronization

A connection exchanges metadata or transfers one revision at one path with the owner’s filesystem Replica. The caller must be the owner or a read-write member in the same Application. All three modes require a User access token with both `read` and `write` for audience and resource `storage:filesystems`. Storage rechecks authorization and Replica availability during the exchange. It uses cached service credentials for rechecks and does not use Device approval, Selection, or provider claims to grant access.

The binary messages are the existing `offs` ordered frames. Each frame is limited to 1 MiB. Metadata exchange also uses the KV session budget for received protocol data. Admission has a 15-second deadline and the exchange has a 120-second deadline; an owner mutation that already passed admission can finish. Storage sends a binary `0` byte after metadata import or upload publication. Upload can acknowledge immediately if the expected revision is already local. Downloads complete only after the client sends binary `0` after publishing the revision. Neither upgrade nor file-session close alone confirms publication. Failed or unacknowledged exchanges do not report success.

No migration is needed: this adapter uses the existing filesystem catalog, persistence, and owner protocols. Use the [Storage OpenAPI document](../../../openapi/storage.json) for the upgrade and ensure contracts.

## Target boundaries

In the accepted target, an Installation Device may hold authorized replicas for multiple Users and Applications. Resource Selection is desired Device replication state; Storage still enforces each Resource's `(User subject, Application)` namespace. Device revocation does not transfer Resource ownership or remotely erase copies.

Device owner/transfer and Device-owned Selection contracts are removed. Storage-owned SQL Selection and connected-peer multi-User replication have focused coverage. KV Selection and native replication have focused coverage across multiple Users and Applications. Filesystem Selection, local deselection/Residency boundaries, and Storage-authorized connected-peer metadata exchange have focused coverage; broader filesystem synchronization, offline convergence, and complete revocation are not qualified. See [target architecture](../../../docs/architecture.md).

Services consume only `ofdb-sql`/`ofdb-kv` in the target: `Database` for lifecycle/synchronization and `Client` for queries/transactions. Transport adapters must not import internal engine or redb crates. Current dependencies are not fully migrated.

Transport choice does not require one shared physical database or one database file per server process.

## Qualification

Protocol unit tests, an attached browser session, and a synchronized SQL result establish different facts. KV, filesystem metadata, and filesystem content require their own evidence. Do not infer backup or multi-Device authorization from a mounted route.

The Password Manager browser test checks automatic upload, subsequent ciphertext updates, restore, and merge through this WebSocket route. This does not qualify continuous delivery, two-Device convergence, durable replay, or other browser engines.

GitHub Actions records qualification results for each tested commit. Do not present a past run as current evidence.
