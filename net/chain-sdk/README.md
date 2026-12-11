# Direct Chain SDK

`of-chain-sdk` exchanges application-registered SQL and KV history and
native filesystem replicas without Installation services. Each Peer has an independent ACL. A Chain UUID is a namespace, not
proof of access.

## Pairing

Share a public invitation out of band. It carries the Chain UUID, application
protocol, optional public rendezvous base URL, inviter public key, expiry and a
fresh nonce. Verify the inviter key before explicit local approval. Creating or
reading an invitation does not approve either Peer. Repeat approval independently
on the other Peer. The invitation does not start discovery or carry credentials.

## Peer approval and data isolation

Each session requires active approval at both ends. If A and B approve each
other, and B and C approve each other, A and C still cannot start a session
with each other without their own approvals. But with the same Chain UUID,
application protocol, and SQL store registration, B can reconcile history
from A and later reconcile that history with C. This uses two separate
sessions, not message forwarding. The ACL controls sessions, not who can
receive history that an approved Peer already holds.

When two groups must not share history, use separate Chain UUIDs **and**
separate underlying stores. A session across different Chain UUIDs is denied
even if both sides approve each other and register the same store UUID. Do not
register one database in both Chains or copy history between their stores.
A Chain cannot stop an approved Peer from sharing data outside the protocol.

Revocation changes local trust only. An offline Peer can retain stale approval
and try again, but the revoking Peer denies the next session even if the caller
still approves it. Other pairs keep using their own ACLs. On existing sessions,
local revocation cancels authorized work as described for native Iroh below;
a commit that has crossed its final check can still finish. Revocation is not
global and does not erase or recall history already delivered.

Direct approval and store registration are separate from Installation Device
approval, Storage Resource access, and Selection. They do not create or change
any of those records.

## Native Iroh

Enable `native` to create or reopen `NativeChainTrust` in a dedicated local
directory. It persists public identity, a credential reference, the local ACL,
and a client backup ID and revision. Pass the application's platform `SecretStore`; use the unlocked
`default` collection on Linux Secret Service unless the application has its own.
Missing or mismatched keys fail closed. Explicit recovery creates a new key and
keeps the local ACL. Remote Peers must approve the new key and can revoke the old
one. Recovery does not delete a previous credential or any SQL history.

Register the same trusted SQL store ID at both ends, then bind with an explicit
Iroh preset. Pass a fresh Endpoint address to the lower public key to start one
exchange, or use the optional rendezvous adapter below. The other Peer listens automatically. Iroh authorizes the transport
identity using the local allowlist; the SDK then binds mutual Chain admission to
that connection's TLS exporter before exchanging any store identifier. Revocation
cancels local work and blocks later frame I/O and pre-apply checks. It does not
guarantee interruption of an atomic apply already in progress or erase committed history.

Callers supplying a custom `ChainTransport` must provide confidentiality,
integrity, bounded ordered frames, and a fresh channel binding from the transport's
security context. The lower public key starts. Each SQL store admits one
session at a time across all Peers.

To run the restart and convergence test in an isolated, unlocked Linux Secret
Service session:

```sh
cargo test -p of-chain-sdk --features native --test native \
  -- --ignored --exact process::separate_processes_restart_merge_and_require_reapproval_after_key_recovery
```

## Native KV

Before binding, use `NativeChainTrust::register_kv` for an existing `ofdb_kv::Database`,
or `allow_kv` with an application-approved opener for an exact store UUID. The
trust handle supplies the Chain UUID and application protocol. The KV API fixes
the kind and uses the version of the linked KV history facade. Both peers must
register or allow the exact UUID. The opener runs only after mutual admission
and attachment checks; it chooses the local location, not the remote peer.
`kv_database` returns the opened handle. Re-register on restart; the application
owns opening the same database. Opening is separate from history reconciliation:
a failed session can leave an opened database and previously committed batches.

Call `NativeChainPeer::synchronize_kv` from the lower Endpoint key. A store allows
only one history session at a time, across all peers. Work is not queued; retry
with a new connection after failure. The native session uses the KV facade's
8 MiB frame and 64 MiB / 65,536-entry received inventory limits. It adds a 256 MiB
combined frame budget, a 30-second deadline, at most 32 inbound KV sessions and
32 outbound native sessions. An application opener must return promptly.

Run `process::kv_process::separate_processes_introduce_and_reconcile_kv_after_restart`
with the same Linux Secret Service setup as the SQL process test above.

## Native filesystems

Before binding, call `NativeChainTrust::register_filesystem` on each Peer with
its exact Chain UUID, application protocol, filesystem store UUID, metadata
protocol version, and a dedicated local Replica path. To narrow access, use
`register_filesystem_with_policy` for metadata export/import, file operations,
and content publication. Registration is caller-owned and must be repeated
after restart. Approving an Endpoint does not register a store. A Peer can only
introduce a missing Replica at a path already registered locally; it cannot
supply a host path. Use a private parent directory controlled by the application.

Call `synchronize_filesystem` on the lower-key Peer to exchange and acknowledge
metadata. This does not download content or choose Residency. Call
`materialize_file` for each missing revision, using a connected authorized
provider. Either Peer can request content. The requesting Peer must have the
expected metadata; the provider must have the requested revision locally.
`FileSystem::local_content_len` checks local availability without a network
request. Before mounting, set Full Residency through `FileSystem::set_residency`;
that check fails if any required content is missing. A restarted filesystem
handle needs its Residency set again. The SDK does not implement transparent
Passthrough reads or advertise all bytes as available after metadata sync.

Metadata and read-only file sessions use distinct Iroh ALPNs and recheck mutual
admission and the exact store/version. Each session has one stream, bounded
frames and queues, and a deadline. Metadata transfers one bounded snapshot in
each direction; a snapshot that exceeds the frame limit fails. One content
session serves one revision-bound handle. Revocation closes active sessions and
fences later operations, including snapshot import and content publication. It
does not undo an admitted atomic commit or erase a delivered copy.

Run the real Linux mount and peer process test with working FUSE and an isolated,
unlocked Secret Service session:

```sh
cargo test -p of-chain-sdk --features native --test native \
  -- --ignored --exact filesystem::mount_process::full_mounts_converge_after_process_restart_and_offline_mutations
```

The filesystem adapter reuses the bounded Iroh implementation from Storage,
now in `file_system::iroh_transport`. Storage keeps its existing framing and
admission. Chain uses authenticated streams restricted to one plane; the
filesystem facade owns snapshot reconciliation and staged content publication.
The filesystem adapter does not change existing SQL, Storage, or filesystem persistence formats.

## Optional ChainTrust backup

Direct admission reads only local trust. Backup is a separate, explicit action.
Use `backup_checkpoint` to retain the client backup ID and latest local revision
outside the Service Node. Use `seal_backup` with a dedicated, random 32-byte
recovery key. Keep that key outside Storage. Do not use a vault password or an
Account Encryption Key. The format uses AES-256-GCM with a random nonce and
an authenticated format domain. The sealed snapshot contains the selected
client ID, Chain UUID, protocol, Endpoint public key, independent ACL (including
revocations), and revision. It does not contain credential references, private
keys, or vault data. The sealed payload limit is 60 KiB.

Authenticate and explicitly consent before sending the sealed bytes to Storage.
The [Application SDK adapter](../../packages/sdk/README.md#optional-chaintrust-backup)
uses existing authenticated SQL operations. Keep the returned database ID with
recovery metadata. Restore with `NativeChainTrust::restore_backup`, the trusted
client ID, and the latest retained revision floor. It verifies the snapshot
before writing trust, rejects obsolete revisions below that floor, and only
writes into an empty trust directory. It never compares server timestamps or
combines ACLs. A Service Node can delete or withhold a newer backup. If no floor
was retained, older valid backups can be indistinguishable from current ones.
Do not use multiple writers for the same backup ID: a revision floor cannot
distinguish copies from divergent histories with the same revision.

Restore always creates a new Endpoint key. Each desired Peer must approve it
independently before they can exchange data; revoke the old key separately when
needed. Direct sync never checks Storage or falls back to it after failure.

## Validated SQL on caller-supplied channels

`ChainPeer::register_sql` is for already trusted SQL stores. For restore and
independent-history merge, both applications use
`ChainPeer::register_validated_sql` with the same store ID and application
protocol, a dedicated native database, a record policy, and a validator. Open
an empty database for a missing store. Incoming history never goes directly
into that database. The initiator stages the merge with the supplied record
policy; both applications validate the exact candidate before publication. The
validator must not change the candidate. Use a new application protocol when the
validation or record policy changes.

Validated SQL uses the same `ChainPeer::synchronize` channel interface.
The responder issues a fresh operation for each candidate. It keeps the latest
committed receipt per peer and store, atomically with the history. An unknown
or superseded operation does not write a receipt. After an uncertain result,
retry checks the exact operation and restages from fresh snapshots. An unchanged
destination needs no publication. There is no transaction across two Peers:
a committed responder can be ahead of the initiator. Work that has crossed its
final commit check can finish. Routine exchange skips application validation
only when both sides retain the validated binding for this peer and store.

The default `native-replica` feature uses the version 2 validated attachment
and local binding and receipt state. Earlier development validated attachments
and replica journals are not supported. This does not change the trusted SQL
attachment, canonical SQL history, or exported vault data. Resolve pending work
with its original build before switching. Use a dedicated file per native
registration. Validated history stages in bounded memory. Native validated SQL
has Linux controlled-channel and database-reopen coverage, not native Iroh
qualification. See [Password Manager](../../apps/password-manager/README.md#direct-vault-sync)
for browser vault acceptance.

## Native rendezvous

Run `cargo run -p of-chain-sdk --features native --bin chain-rendezvous -- 127.0.0.1:8080`.
For remote use, put the router behind an HTTPS reverse proxy with request rate
and connection limits. The native client accepts HTTPS or HTTP to a numeric
loopback address. Use a dedicated base URL and do not grant this service any
application or Installation credentials.

`NativeChainPeer::heartbeat` advertises the supplied local Iroh IP/socket and
relay addresses. Call it periodically (for example every 20 seconds with the
standalone server's 60-second presence TTL). Each refresh signs a fresh,
single-use 15-second challenge with the local Endpoint key. The proof binds the
Chain UUID, Endpoint ID, challenge, and address list. There is no persisted
state, listing API, message queue, or data plane. Restart invalidates old
challenges and hints. The v1 HTTP control protocol does not change ChainTrust,
existing native ALPNs, or persisted application data.

Use `synchronize_with_rendezvous` for SQL or `resolve_rendezvous` before an
existing native call such as `synchronize_filesystem`. Start attempts from
commit, wake, focus, and explicit requests without requiring positive presence.
Both methods keep the caller's known addresses; without a hint, Iroh can still
use those addresses or its configured discovery. Rendezvous alone cannot
connect an ID-only address during an outage unless Iroh has another address
source. New attempts fetch a new hint; an established session does not use
rendezvous. Applications schedule heartbeats and connection attempts separately.

Presence only indicates a recent signed registration. Anyone who knows a
Chain UUID and Endpoint ID can request that Endpoint's hint. A registration
or reply is not proof of reachability or authorization. Never approve an
Endpoint because of a hint. The native SDK checks the local ACL before looking
up an address and Iroh and Chain admission still authenticate the session.

The rendezvous operator and its HTTPS proxy see Chain UUIDs, Endpoint public
keys, client source IPs, advertised socket and relay addresses, and timing.
Other callers who know the UUID and Endpoint ID can see advertised addresses.
An untrusted service can withhold or falsify dial hints, not authenticate as
the approved Endpoint. Advertise only addresses you intend to disclose. An
Iroh relay can see Endpoint identifiers, connecting IPs, traffic timing, and
size, but does not receive Chain UUIDs from this control protocol or plaintext
sync history from the end-to-end encrypted Iroh session. Neither service
receives private keys or vault secrets from this adapter. Do not log request
bodies or use a Chain UUID as an authorization credential.

For a relay-only qualification run, configure an actual Iroh relay and run:

```sh
CHAIN_TEST_RELAY=https://your-relay.example/ cargo test -p of-chain-sdk --features native \
  --test native rendezvous::discovery_and_recovery_reconcile_sql_over_relay_only -- --ignored --exact
```

The test disables direct IP transports. The local Linux SQL run passed with a separate Iroh relay 1.4.1 process.
It does not qualify WAN, NAT traversal, or other platforms.

## Limits and compatibility

The native Iroh SQL path exchanges routine history for stores the application already trusts.
It does not validate a vault, introduce a missing store, or implement guarded
publication. Do not use it to restore a vault or merge independently created
vaults. Native Iroh has separate-process Linux loopback coverage. Other platforms,
WAN, and NAT traversal are not qualified.

Native local ChainTrust is v2; v1 trust directories are rejected without
migration. Use a new directory and re-pair development Peers. The backup
format starts at v1. Invitation JSON, native Iroh ALPNs, controlled Chain
admission, and SQL history wire and data formats are unchanged. Native KV
retains its separate v1 ALPN and existing KV database and history formats.
No existing Installation state is imported.

## WebRTC for browser Direct Chain

WebRTC is the selected browser transport for Direct Chain. The browser
`chain-webrtc` feature remains opt-in; generic Iroh WASM is not a second Direct
Chain transport. Native Iroh and Installation-based sync are unchanged.

The optional rendezvous router can exchange complete SDP offers and answers
with ICE candidates gathered before publication. The lower Endpoint key offers;
the higher key answers the same attempt. One attempt per Chain and Endpoint
pair can live for at most 30 seconds. Attempts are in memory only. The route
limits each SDP to 16 KiB, each request to 64 KiB, and the server to 256 live
attempts. It does not carry store IDs, ACLs, or history.

Publication uses the existing one-use rendezvous challenge and a separate
Ed25519 signature domain. Description lookup is a public hint for callers who
know the Chain and Endpoint pair. The service sees SDP, including ICE addresses
and short-lived ICE credentials. Do not treat a lookup or an open DataChannel as Chain admission.

Opt in with `of-chain-sdk/webrtc-native` for `NativeWebRtc`, or
`ofdb-wasm/chain-webrtc` for `WebRtcChainPeer` and `WebRtcChainAttempt`. Connect the
same registered store IDs on both Peers. Give each Peer the other independently
approved Endpoint key. The lower key gathers a complete offer, and the higher
key gathers an answer from that offer. Pass the answer to the offerer's
`synchronize` (SQL) or `synchronize_kv` (KV) call. Each attempt can be used only once. The caller registers
trusted databases, confirms each approval, and schedules polling and retry.

On a secure browser origin, `WebRtcChainPeer.create_local` creates an Endpoint
identity and empty ACL. `open_local` restores the exact named Chain/protocol
record or fails without generating a replacement key. The handle holds an
exclusive Web Lock until released. IndexedDB stores the AES-GCM-sealed seed
and ACL with a non-extractable Web Crypto key. Approval and revocation update
local admission only after storage commits. This is origin-local protection,
not protection against same-origin code or rollback of the browser profile.
Clear site data only if the User accepts losing this identity and ACL.

Mount or reverse-proxy both `/chain-rendezvous/v1` and
`/chain-rendezvous/webrtc/v1` on the app's origin to use browser
`publish_signal` and `lookup_signal`. The client omits credentials and refuses
redirects. It signs with the local Endpoint key and does not send the seed.
Check the returned attempt UUID before using an answer. For native SQL,
`ChainPeer::synchronize_webrtc_sql` and its `NativeChainTrust` forwarding method
can poll and publish through `RendezvousClient` without an Iroh listener. The
caller chooses the store, ICE configuration, and retry schedule. Linux x86-64
headless Chromium 158 and the native SDK passed SQL restore and offline
convergence through this helper with either side offering, both directly and
with local UDP TURN. The tests verify restart, cancellation, duplicate-call
rejection, and rendezvous loss after admission. This does not qualify WAN,
other browser engines, mobile, or the Password Manager workflow.

The adapters use one newly created reliable, ordered `DataChannel` and bind
mutual Chain admission to the negotiated offer and answer's DTLS SHA-256
fingerprints and ICE credentials. Store attachment follows admission. Both
ends use canonical SQL history for SQL stores: IndexedDB memory staging in the
browser and the existing native facade on native. Only use SQL sync for an
already trusted database when using the raw SQL attachment. That attachment does
not replace application-specific validation or guarded Replica publication.

For KV in the browser, open the public WASM `KvDatabase` with a stable local
name, then pass it to `WebRtcChainPeer.register_kv(storeId, database)`. On
native, open `ofdb_kv::Database` and register it with `ChainPeer::register_kv`.
Re-register the opened database after restart. Both sides must register the
exact store UUID. The KV adapter uses the same kind/version attachment and
canonical KV history protocol as native Iroh. It does not introduce databases
or use Storage. Each store admits one session at a time across all peers.
Revocation cancels pending I/O and blocks later apply; it does not roll back an
issued commit or delete any local data.

The receiver checks frame size before reassembly: 1 MiB for SQL and 8 MiB for
KV. Fragments are at most 16 KiB, with a 513-message adapter queue (at most
8 MiB plus 16 KiB). The sender waits for the channel buffer before sending
more. These bounds do not cover internal WebRTC buffers. Setup and exchange
have deadlines. The opt-in WASM artifact reserves a 4 MiB Rust stack for KV
imports. Ordinary browser builds do not enable this feature.

`WebRtcChainPeer` and `WebRtcChainAttempt` replace the SQL-specific names in the
opt-in WASM API. IndexedDB data, trust records, and existing SQL and Iroh wire
formats do not change. No migration is needed.

The external KV test uses Linux x86-64 headless Chromium 159, IndexedDB, and a
native WebRTC process with redb. Both offerer roles passed direct ICE and local
UDP TURN (coturn 4.6.1). The harness passes SDP out of band. It does not test
rendezvous deployment, WAN traversal, mobile, or other browsers.

```sh
wasm-pack build db/wasm --target web --dev --out-dir ../../.tmp/webrtc-wasm -- --locked --features chain-webrtc
cargo test --locked -p of-chain-sdk --features webrtc-native --test webrtc_kv --no-run
node net/chain-sdk/tests/webrtc-kv/run.mjs <playwright-index.mjs> <chromium-binary> .tmp/webrtc-wasm <webrtc_kv-test-executable>
```

Set `CHAIN_TEST_NATIVE_OFFERS=1` to reverse the offerer. Set `CHAIN_TEST_TURN` to
a JSON object with `urls` (one `turn:` URL), `username`, and `credential` to
require relay candidates at both peers and run with relay-only ICE policy.

## Optional WebRTC for browser filesystem pulls

The optional browser filesystem path has local Linux Chromium coverage with a
native provider and direct, out-of-band SDP. It uses IndexedDB for metadata and
OPFS for explicitly fetched content revisions. Metadata convergence does not
mean content is resident. This does not qualify TURN, rendezvous, browser Full
Residency, Passthrough, browser-to-browser filesystems, or other platforms.
