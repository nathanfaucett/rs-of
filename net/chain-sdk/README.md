# Direct Chain SDK

`of-chain-sdk` exchanges application-registered SQL history without Installation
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

## Limits and compatibility

This path exchanges routine history for stores the application already trusts.
It does not validate a vault, introduce a missing store, or implement guarded
publication. Do not use it to restore a vault or merge independently created
vaults. Iroh is tested on Linux loopback between separate processes with relays
and discovery disabled. Other platforms, actual relay routes, and WAN are not
qualified. Rendezvous is separate from invitations and this transport.

Native ChainTrust, invitation JSON, and the native Iroh ALPN start at v1, with no
migration or downgrade. Existing controlled Chain admission and SQL history
wire and data formats are unchanged. No existing Installation state is imported.
