# Direct Chain SDK

`of-chain-sdk` exchanges application-registered SQL and native KV history without Installation
services. Each Peer has an independent ACL. A Chain UUID is a namespace, not
proof of access.

## Pairing

Share a public invitation out of band. It carries the Chain UUID, application
protocol, optional public rendezvous base URL, inviter public key, expiry and a
fresh nonce. Verify the inviter key before explicit local approval. Creating or
reading an invitation does not approve either Peer. Repeat approval independently
on the other Peer. The invitation does not start discovery or carry credentials.

## Native Iroh

Enable `native` to create or reopen `NativeChainTrust` in a dedicated local
directory. It persists only public identity, a credential reference, and the
local ACL. Pass the application's platform `SecretStore`; use the unlocked
`default` collection on Linux Secret Service unless the application has its own.
Missing or mismatched keys fail closed. Explicit recovery creates a new key and
keeps the local ACL. Remote Peers must approve the new key and can revoke the old
one. Recovery does not delete a previous credential or any SQL history.

Register the same trusted SQL store ID at both ends, then bind with an explicit
Iroh preset. Pass a fresh Endpoint address to the lower public key to start one
exchange. The other Peer listens automatically. Iroh authorizes the transport
identity using the local allowlist; the SDK then binds mutual Chain admission to
that connection's TLS exporter before exchanging any store identifier. Revocation
cancels local work and blocks later frame I/O and pre-apply checks. It does not
guarantee interruption of an atomic apply already in progress or erase committed history.

Callers supplying a custom `ChainTransport` must provide confidentiality,
integrity, bounded ordered frames, and a fresh channel binding from the transport's
security context. The lower public key starts; overlapping SQL sessions for the
same Peer and store do not run together.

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

Validated SQL uses the same `ChainPeer::synchronize` channel interface. An exact
snapshot revision and operation receipt come from the SQL facade. The responder
records the receipt and applies the candidate in the same guarded transaction.
If the response is lost, retry resolves the exact operation and restages from
fresh history. There is no transaction across two Peers: a committed responder
can be ahead of the initiator until retry. Work that has already crossed the
final commit check can finish. Routine exchange skips application validation
only when both sides retain the validated binding for this peer and store.

The default `native-replica` feature adds a distinct version 1 attachment and a
local-only binding and pending-operation tag. It does not change the existing
trusted attachment, SQL history wire format, or exported data. Use a dedicated
file per registration. Validated history is staged in bounded memory. This
slice is qualified on Linux with controlled channels and reopened databases;
validated SQL over Iroh, browser direct sync, and Password Manager integration
are not qualified.

## Limits and compatibility

The native Iroh SQL path exchanges routine history for stores the application already trusts.
It does not validate a vault, introduce a missing store, or implement guarded
publication. Do not use it to restore a vault or merge independently created
vaults. Iroh is tested on Linux loopback between separate processes with relays
and discovery disabled. Other platforms, actual relay routes, and WAN are not
qualified. Rendezvous is separate from invitations and this transport.

Native ChainTrust, invitation JSON, and the native Iroh ALPN start at v1, with no
migration or downgrade. Existing controlled Chain admission and SQL history
wire and data formats are unchanged. Native KV uses a separate v1 ALPN and the
existing KV database and history formats. No migration or fallback is needed.
No existing Installation state is imported.
