# @ofsdk/sdk

Framework-independent browser composition for signed-in Storage and [account-free direct peer transport](direct-peer-transport.md). The two paths are independent. Workspace-only package; registry publication and SSR/native/confidential-client qualification are not included.

Build with `pnpm frontend:prepare` from the repository root. Use a ready local Installation and the app’s actual callback and Application URIs. An unsigned browser starts with no restored User.

```ts
import { createBrowserApplicationSdk } from "@ofsdk/sdk";

const sdk = await createBrowserApplicationSdk({
  nodeOrigin: "https://node.example",
  redirectUri: "https://app.example/callback",
  applicationUri: "example.application",
  name: "Example",
});
const unsubscribe = sdk.subscribe((session) => {
  // Update the app view. Session snapshots do not contain tokens.
});
// Choose one on load, according to the current route:
await sdk.restore();
// await sdk.handleSigninCallback(new URL(window.location.href));

// On a sign-in action: await sdk.signin();
// On a sign-out action: await sdk.signout();
unsubscribe();
sdk.dispose();
```

Keep local database startup independent of discovery. The browser factory reads the Node setup descriptor for missing service URLs. `NodeSetupRequiredError` means a known incomplete setup state; a failed request or invalid descriptor reports a different error. The app supplies the setup link and owns navigation. Explicit `idpBaseUrl` and `storageBaseUrl` skip Node discovery. Provide `clientId` and `applicationUri` for a configured fixed Client. Use `new ApplicationSdk(options)` for full OIDC configuration.

`getAuthorizationUrl()` delegates to OIDC for applications/platforms that own navigation. `startRegistration()` delegates the existing registration navigation; neither is a new OAuth flow. Configuration is copied, immutable per instance, and requires an Application URI, IdP base, Storage base (exposed via `sdk.storageBaseUrl`), and callback URI. `clientId` is optional: project-owned onboarding supplies logical `registration.application.uri` as `application_id`, not a chosen Client ID. The authorization UI registers on Accept under the permitted User's authentication and returns the IdP-issued `client_id` with `code`, `state`, and `iss`. OIDC validates PKCE/state, destination, issuer, and any known ID. After exchange, it authenticates the generated owner `getClient({ clientId })` call with the obtained access token and requires the returned Client ID and server-owned Application URI to match before retaining the issued ID or tokens. Fixed-ID callbacks, refreshes, and verified identity establishment (including reload and Storage access) also validate this mapping. A confirmed mismatch retires SDK authentication; metadata request failures never establish a new authenticated identity. SDK identity and Storage use that actual ID; preprovisioned fixed IDs remain supported. Project-owned generated IdP requests are the default; service prefixes are retained. The configured IdP's discovery supplies the canonical issuer, which can differ from its listener address.

## Identity and lifecycle

Password Manager and Logger use `@ofsdk/sdk/node-origin` to validate a Node origin and save a browser preference under separate keys. Each app supplies its configured default and manages session changes. Reset removes only that app’s override.

Sessions are frozen token-free snapshots with `status`, optional `identity` (issuer, User subject, Application URI, client ID), optional trimmed `userName` (from `preferred_username`, falling back to `name`) and `userEmail` (from `email`), and instance-local `generation`. States are `initializing`, `unauthenticated`, `authenticated`, `ended`, and `disposed`. Subscription immediately delivers the current snapshot; unsubscribe stops future delivery. Disposal delivers the final retirement notification, clears subscribers, and is idempotent. Ended capabilities cannot restart. Explicit sign-in can start a new generation after sign-out cleanup succeeds. Dispose only when retiring the SDK and its local credentials; disposed instances cannot restart.

Callback/restoration and Storage access use OIDC's `getVerifiedIdentity()`: obtain/renew an access token, use that exact token at the configured owner's userinfo endpoint, validate its nonempty subject, and bind the result to the unchanged credentials and discovered issuer. The OIDC result includes the verified token for the SDK's private Storage provider; it is never included in SDK snapshots or notifications. Storage exchanges only that verified token, without a second token acquisition. If credentials renew during userinfo within the same live OIDC context, OIDC discards the obsolete result (including obsolete errors) and retries current credentials; a stale read is not a terminal authentication failure. Clearing credentials, explicitly replacing them, or starting a validated code callback invalidates that identity operation instead: it cannot retry or read a replacement context's persisted credentials. Authentication is **not** inferred from token presence, decoded JWT claims, or a no-code callback. This qualifies the trusted HTTPS discovery/token/userinfo workflow, not independent client-side ID-token signature verification. Trust the configured IdP and deploy browser-trusted TLS.

Renewal is demand-driven. The OIDC client coalesces requests in one instance and can use a winning renewal from another tab. Renewal for the same login retains the exact session snapshot. A replacement login, even for the same User, or sign-out in another tab retires the previous generation without adopting the replacement automatically. A changed issuer/subject, missing credentials, invalid userinfo, or terminal authentication rejection retires the context and requires sign-in. Connectivity failures and resource/userinfo authorization denials do not indiscriminately erase an established session. Errors exposed by the SDK are bounded messages without provider bodies, callback parameters, or credential-bearing causes.

Local sign-out clears this client's credentials and pending transactions, invalidates retained Storage capabilities and connection requests, and notifies listeners **before** provider network work. `signout({ provider: true, redirectUri })` additionally delegates provider logout and returns `providerLogout: 'initiated' | 'failed' | 'not-requested'`. A provider failure cannot undo local termination. Initiating logout is not proof of provider-session termination or token revocation. Already-sent requests/writes are not canceled. The session does not poll or renew in the background. Sign-out does not guarantee remote revocation.

## Persistence and redirect continuity

The SDK explicitly uses the OIDC client's `local` policy: access/refresh tokens and pending state-bound PKCE verifiers persist in localStorage across full-page authorization redirects and reloads. A new runtime can consume the pending transaction once. Cache namespaces bind the immutable IdP base, optional preprovisioned OAuth Client ID, redirect URI, and registration metadata (including Application). Issued IDs persist separately inside that same namespace across reload/refresh and local sign-out; acquiring an ID does not change the cache namespace. One client clearing its state does not purge other clients. Unsafe old authority-only keys are ignored, not read or migrated; users must sign in again. Old plaintext legacy entries can be removed manually through browser site-data controls.

Browser storage must be available for this redirect policy. Credentials are plaintext to same-origin JavaScript and exposed to XSS, browser extensions, and local inspection; this is not a secure vault or an encrypted token store. No decrypted secrets or secret mutations are stored there. OIDC's separate memory mode does not persist credentials and cannot continue a full-page redirect in a new runtime. Sign-out writes a scoped, non-secret marker before removing credentials. If removal fails, the SDK reports incomplete sign-out and the marker blocks restore after reload. Retry `signout()` to complete cleanup without clearing site data or deleting local databases. If the browser blocks both writes and removals, the current session still stops but the SDK cannot record sign-out durably. Local sign-out cannot establish deletion of data by the provider or defeat a compromised browser.

## Named SQL sync

See [persistence sync levels and recipes](../../docs/persistence-sync.md) to choose between a caller-managed history exchange, direct peer transport, and named Storage sync.

After authentication and app consent, call `sdk.attachSqlDatabase({ database, resourceId?, creationKey?, records?, validate? })` with the same persistent handle returned by `Database.open(name)`. Omit `resourceId` to use `creationKey ?? database.storageName` as the Storage creation key and label in the signed-in User/Application namespace (`creationKey`, if supplied, must be a trimmed non-empty string up to 128 UTF-8 bytes and cannot be combined with `resourceId`). Supply `resourceId` to sync with a known SQL Resource, such as one shared by another User. The SDK uses that ID directly and does not look up a creation key or create a Resource. Storage still checks access. The SQL WASM facade owns exchange and publication recovery. The SDK supplies authorized Storage sessions and wakes SQL sync on local commits and browser reconnect or focus. The app owns its data format, the open database handle, and any `Database.onCommit` subscription for its local view.

Use one separate persistent local database per Resource. Keep that mapping in the app across detach, sign-out, and restart. Do not attach a database that contains another Resource’s history: attach does not replace local history, and the SDK does not persist or enforce this mapping. The SDK rejects in-memory databases.

For a shared Resource, sign in as the member in the same Application. Ongoing named sync uses Bidirectional sessions, so it needs a read-write grant and a token with both actions. Supplying a Resource ID does not choose Pull-only sync. Storage supports Pull separately for read-only members.

Set the optional `onSyncStatus` callback once in SDK options. Each status includes `databaseName`; failure status includes the original `Error`, or an `Error` whose `cause` is the original non-Error value. Expected cancellation and late failures after detach or login replacement are not reported. The app owns status display and notices. The returned `detach()` stops and awaits the attachment without signing out or closing the database. Await it before closing the database. An attachment does not follow another login.

## Context-bound Storage and ownership

After callback or restoration establishes authentication, `sdk.storage()` returns a frozen `ScopedStorage` bound to that login. Use it for SQL, KV, and filesystem catalog operations, Resource Grants, explicit SQL execution, and filesystem connections. It rejects work from an obsolete login and does not expose tokens or raw sockets. OIDC owns identity verification and access-token renewal. Scoped Storage owns action-specific token exchange and does not cache Storage tokens. Explicit service URL prefixes and the issued OAuth Client ID are preserved. Catalog discovery does not grant filesystem access; Storage enforces authorization on the server.

```ts
const storage = sdk.storage();
const resources = await storage.listFileSystems();
const created = await storage.createFileSystem("Example");
// Pass this capability directly to the existing collection adapter:
const collection = createStorageCollection({
  client: storage,
  userId: sdk.session.identity!.subject,
  applicationId: sdk.session.identity!.application,
  filesystemId: created.id,
  directory: "records",
  schema: recordSchema,
  getKey: (record) => record.id,
});
await collection.preload();
// Application session subscriber: synchronously retire views and invoke cleanup.
// Dispose dependent live queries before their source collection.
await collection.cleanup();
```

`createStorageCollection` above is imported by the application from `@ofsdk/storage-db-collection`, **not** by the SDK. The adapter consumes the Storage owner's structural connection seam (`socket` events, `request`, `close`); it retains all schema/path validation, optimistic settlement, reconciliation, deadlines, explicit Refresh, and collection cleanup logic. The app owns Filesystem ID selection, schemas, editor state, navigation, subscriptions, and official TanStack Svelte bindings. Neither package depends on the other, and there is no SDK collection registry or Svelte wrapper.

**Handoff:** the scoped adapter owns an open attempt until `openSocket()` successfully resolves. It closes failed, canceled, or obsolete opens before rejection, including a socket that finishes opening after retirement. Successful resolution transfers cleanup responsibility to the recipient; when the adapter awaits this capability, the adapter owns the adopted connection and closes it through its existing `cleanup()` (including disposal racing adoption). A direct caller must likewise close every successfully returned connection. Do not open a connection separately and then open another for the adapter. SDK disposal does not close an already transferred connection a second time; its synchronous notification lets the application dispose the adapter. Close is idempotent.

The connection guard exposes only `close`/`error` lifecycle event subscription, guarded `request`, and `close`, not raw `send` or the credential-bearing socket URL. Lifecycle events are fresh, payload-free events on an isolated EventTarget; listener receivers, targets, current targets, and event paths never expose the transport. Requests check the captured context before enqueueing, before sending queued work, and after completion; ended handles cannot initiate work or return late results as current success. Pending opens share a context abort signal, combined with the caller's optional signal. This is local cancellation, not proof that a remote create/write was canceled. Late operation results cannot become successes in a replacement context. Already-sent mutations are never automatically replayed.

Renewal for the same verified identity retains the session and open collections. Filesystem-only switching is app/adapter cleanup, not an authentication reset. Retire the view/adapter synchronously on any generation or authenticated-state change; create a new SDK instance when changing configuration or after ending/disposal. Storage denials (including 401/403) and transient network failures reject the resource operation without automatically ending authentication. Terminal OIDC credential/identity failure still ends it. The filesystem adapter reuses a healthy connection or explicitly reopens a failed one on Refresh. This is not polling, push synchronization, or token revocation.

## Local Peer approvals

`PeerApprovals` takes the local public key, an initial list, and an optional persistence callback. The caller owns persistence and loads its identity separately. Removing a key invalidates its current approval immediately; retry a removal if it could not be saved. The [signaling client](../signaling-client/README.md) supplies optional presence hints. `watchApprovedPeers` reports the approved list even when signaling is unavailable. Presence never grants approval.

`createRoomPhrase` generates a 12-word BIP-39 discovery phrase. `deriveRoomId` hashes its 16 decoded entropy bytes with the domain label `of/direct-peer-room/v1` followed by a zero byte. `normalizeRoomPhrase` trims, lowercases, and collapses the words. Do not reuse a vault recovery phrase or send the phrase or entropy to the signaling server. One phrase is one private Room: it is stable across restarts, the application keeps it on its own devices, and it is shared only with the devices that join that Room.

### Browser peer store

`watchPeerPresence` joins one Room through the SDK and reports approved Peer presence hints (`recent`, `absent`, `unknown`) without giving the caller a Room handle or a transport. Use it for a Settings preview before direct sync is enabled; `watchApprovedPeers` covers an already joined Room. Room access flows through the SDK, so applications do not import the signaling client.

`getBrowserPeerStore()` returns one shared `BrowserPeerStore` per origin. It loads a nonextractable Ed25519 device `identity` from origin-local IndexedDB — created once per origin, with simultaneous first launches converging on one key — plus the persistent `approvals` ACL and device `settings` (`signalingUrl`, `roomId`). Use `addApproval`/`removeApproval` and `watchApprovals` for approvals and `saveSettings`/`watchSettings` for settings; both watch functions emit the current state and then updates. Approvals keep the `PeerApprovals` semantics: duplicate adds and removals are idempotent, invalid and local keys are rejected, and a removal whose durable write fails stays revoked in the current runtime and reports that it must be retried. `removeApproval` also broadcasts the key to live tabs on the origin so they stop using it immediately, even when the write fails. Applications keep labels, consent, and application policy.

| BIP-39 phrase                                                                                   | Room ID                                                            |
| ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| `abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about` | `b0978083b86f2337381227e1e3169a5455c2b865c49c27b802e780a013539037` |
| `legal winner thank year wave sausage worth useful legal winner thank yellow`                   | `4bf0569dd7a2c8764df73525224b5f319e1845af7d0ffe8dfee5ff91213d3c0c` |

## Pairing invitations

Pass a `PeerIdentity`, `PeerApprovals`, a signaling URL, and the Room `phrase` to `PeerPairing.invite`. It joins a fresh one-time UUID Room, and the `invitation` carries the signaling URL, not the phrase. Encode `invitation` with `pairingQuery` in the query of the app's HTTPS URL. Keep the link private: it can contain signaling credentials. The app host and its proxies can see these values in the initial request. On the other device, parse and clear the invitation parameters, then pass the invitation and an `adopt` callback to `PeerPairing.request`. After confirmation, the inviting peer sends the phrase encrypted using ephemeral keys authenticated by the signed pairing messages. The joining peer calls `adopt` before recording approval. The app displays the key from the `review` state and calls `confirm` only on the inviting device, after the User compares the fingerprint. `watch` emits the current state and returns an unsubscribe function.

Only the inviting device reviews a key. The joining device admits that key when it verifies the signed `accept`, because it already trusted the invitation link it opened. Each message signs the exchange Room, message type, both keys, and both connection IDs. The inviting device accepts one request; it reports `complete` only after it verifies the final confirmation. The joining device reports `complete` when it saves its approval and sends that confirmation. Call `reject` or `cancel`, or abort the caller signal, when leaving the UI. Rejection, disconnect, or five-minute expiry ends the local exchange without undoing any approval already saved. Use a new invitation to retry. This protocol does not start WebRTC or attach any store, and it never joins the Room that the pair synchronizes in.

## Signed-in File System sync

Call `sdk.attachFileSystem({ fileSystem, name?, onStatus?, onSync? })` after sign-in and consent. Pass the same persistent `FileSystem.open(name, { peerId })` handle that the app uses offline. Use a stable peer ID encoded as a raw Ed25519 public key in lowercase hex. It labels File System metadata and does not grant access or Device approval. Storage resolves `name ?? fileSystem.storageName` in the verified User/Application namespace (`name`, if supplied, must be a trimmed non-empty string). The adapter exchanges KV metadata, then transfers missing file revisions through the existing `offs` read-only file sessions. SQL and File System attachments share one foreground check per minute per SDK session. Storage checks resource-scoped watermarks. Each File System check has its own 15-second timeout and reports its result before the next check. An unchanged File System watermark skips metadata reconciliation and file transfer. Reconnect and return to the foreground also trigger a check. No local file is removed by detach or sign-out.

The attachment runs its first exchange and then wakes on browser reconnect, focus, page show, return to visibility, and local File System writes through `FileSystem.onMetadataChange`; no application wake call is needed. `onSync` can trigger another local read if content was pending. Await `detach()` before closing the caller-owned handle. See [Storage sync architecture](../../services/storage-service/docs/sync-architecture.md) for the transport boundary and limits.

Signed-in SQL and File System attachments run one exchange at a time. After a transient failure, they retry up to eight times with increasing delays capped at 30 seconds. SQL also retries when a local commit changes the destination revision before publication. Another wake can start a new round after the retry limit. Access denial retires the attachment. Validation failures report an error and do not start automatic retries. If a browser cannot read the status of a failed WebSocket upgrade, the attachment treats it as a transport failure and applies the same retry limit.

## Direct-peer File System sync

`watchFileSystemSync(fileSystem, peer, options)` attaches an open [`@ofsdk/file-system`](../file-system/README.md) handle to approved peers over the generic frame transport. The File System owner reconciles pending KV metadata from both peers. A new attachment, a failed metadata exchange, or a gap in the change log requires full reconciliation. Both peers then request missing Content Revisions on the same connection. The File System owner selects work from committed changes and validates each transfer. Only one file transfer runs at a time on that connection. `fileSystemPeer({ room, identity, approvals, watchRoom? })` builds the peer from approved direct-peer connections. Supply `watchRoom` if the room can change, for example after reconnect. Both ends must use the same `store`. Both peers must run the same build. Recreate development File System Replicas that an earlier build wrote.

The watcher runs at attach and wakes on browser online, focus, page show, visibility, approved-peer changes, and local File System writes. An idle remote watcher wakes on a signed connect request from an approved peer in the same metadata scope. The request does not grant access or replace the transport handshake. No application wake call is needed. `close()` cancels the round, waits for it to finish, and does not delete local files.

The direct-peer adapter is experimental. Two-profile Chromium loopback covers an encoded photo corpus larger than 100 MiB. A new attachment starts with full reconciliation. More than two peers are unqualified. This path is separate from signed-in Storage restore.

## Checks and limits

`pnpm --filter @ofsdk/sdk test` runs real OIDC workflows against controlled HTTP/browser responses. Tests cover guarded list/create/open, obsolete token exchanges/discovery/create/open completions, queued and late connection requests, one-owner/idempotent cleanup, caller cancellation, callback-generation replacement, Storage denial versus transient failure, fresh-runtime redirect continuity, reload, metadata/prefixes, invalid/no-op/substituted callbacks, client isolation, renewal/concurrency, identity changes, missing credentials, denial versus transient/terminal failures, local logout with failed provider discovery, unsubscribe, and disposal during discovery/callback/renewal.

Controlled responses do not qualify a deployed provider, provider logout, or cross-Node authorization convergence or replication. The [Password Manager](../../apps/password-manager/README.md) exercises named attachment through this SDK on a real backend.

## Explicit SQL capability

Storage access, sign-in and restoration never create databases or initialize schemas.
The application chooses a stable logical key and explicitly requests provisioning:

```ts
const storage = sdk.storage();
const database = await storage.ensureDatabase({
  creationKey: "app-chosen-key",
  name: "Example",
});
await storage.executeSql(
  database.id,
  {
    statements: [
      {
        sql: "CREATE TABLE IF NOT EXISTS records (id TEXT PRIMARY KEY, content TEXT NOT NULL)",
        params: [],
      },
    ],
  },
  ["write"]
);
const snapshot = await storage.executeSql(
  database.id,
  {
    statements: [{ sql: "SELECT id, content FROM records", params: [] }],
  },
  ["read"]
);
```

`executeSql(id, request, actions, signal?)` requires explicit exchange actions;
Storage independently authorizes parsed operations. Mixed read/write batches need
both actions. All operations accept an optional cancellation signal as the last
argument and use the captured authentication generation. Disposed/retired handles
cannot send new work or expose obsolete completions; same-identity renewal retains
them. Database denial does not imply terminal IdP failure. Cancellation cannot
undo a committed remote operation; arbitrary mutations are never replayed.

`ensureDatabase(request, signal?)` returns a resource, not an SQL connection or a
schema-ready promise. A key names one namespace-scoped logical identity permanently;
its first accepted label is not identity. `410` means deleted (do not auto-recreate),
`409` means fenced, and `503` means unavailable content/authorization. A caller can
inspect `DatabaseOperationError.status` from `@ofsdk/storage-client`, without
retaining provider bodies. Only an explicit different key creates a replacement.
The unkeyed `createDatabase(name?, signal?)` intentionally allocates a fresh identity
on every successful invocation and is not an ensure/retry primitive.

See the [Storage SQL contract](../../services/storage-service/docs/api.md)
for identity derivation, offline-Node limits, wire values, request/result bounds and
atomic rollback. The app owns default selection, schema/version transactions and
collection lifecycle. The SDK owns none of those policies and selects no Devices.
