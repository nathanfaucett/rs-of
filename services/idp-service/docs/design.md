# IdP design

The IdP provides conventional OAuth 2.0 and OpenID Connect. Definitions are in the [IdP glossary](../GLOSSARY.md); security invariants are in [local security](local-security.md). Exact HTTP routes and schemas belong to [the IdP OpenAPI contract](../../../openapi/idp.json).

This document describes current behavior. In the [target architecture](../../../docs/architecture.md#nodes), issuer keys are data on a Node, encrypted with a secret that only the services have.

For implementation navigation, see [runtime IdP route registration](../../idp-server/src/router/openapi_router.rs), [unified owner composition](../../unified-server/src/runtime.rs), and [system tests](../../../tests/system/README.md).

## Ownership and local trust

IdP owns Users, credentials, Applications, OAuth Clients, grants, and issuer keys. The Device context owns Device records, endpoint identity, approval/revocation, and configuration. Management owns roles and permissions and authorizes administration; it does not own Device records.

Each Node must evaluate identity and policy against trusted local state. The issuing authority also checks current grant state. Bundled composition may call local owner services directly. Independent deployment uses authenticated service APIs. Neither mode may read another owner's repositories or require a live central authority for every operation.

Missing, invalid, conflicted, or locally revoked trust denies. A network partition alone does not revoke valid local trust.

## OAuth Clients and consent

Use standard discovery, authorization, token, UserInfo, JWKS, PKCE, and refresh-token behavior. Key-based authentication does not replace OAuth/OIDC.

Public Client onboarding is permission-gated administration, not proof of authority supplied by an Application URI. Registration requires the Installation-scoped Client-registration permission. Creating a previously unknown Application requires its separate creation permission before any write. Onboarding does not grant later administrative CRUD, infrastructure provisioning, or User consent.

Consent display exposes only allowlisted public Client and Application metadata. Secrets, verifiers, private keys, and administrative grant settings stay excluded. User approval remains bound to the persisted Client, redirect URI, and scopes.

## Local owner operations

`OAuth2Service` keeps its persistence adapters, key service, and OAuth configuration private. Inject adapters at construction; use service operations for OAuth, consent, identity administration, and provisioning. Node setup uses `OwnerProvisioner` for retained intent and recovery checks. Signer operations return public evidence only. Setup records the public attempt before the IdP writes private signer material, and retry verifies that evidence without generating a replacement.

This Rust interface has no compatibility layer. OAuth/OIDC behavior, persisted setup and credential formats, and synchronization protocols do not change.

## Identity and issuer keys

A token subject is a stable Principal identity, not a raw authentication key or transport endpoint. Root rotation changes key ancestry without requiring a new User subject.

The IdP publishes the active issuer key through JWKS. Its private material is encrypted with AES-256-GCM in the `idp-private-keys` KV database. Each write uses a fresh random nonce and authenticates the record identifier. Standalone services use `idp-keys.redb`. Unified uses `unified.redb`. An IdP that [uses a Node](../../data-node/README.md#accept-services) keeps the encrypted records on that Node. The Installation’s issuer key ID is independent of the serving Node. Database replication is a separate deployment concern.

Setup creates an owner-only `idp-signing.secret` in the services data directory. An IdP that uses a Node has no data directory and reads the secret from the path in `signing_secret`. Back it up separately. Never include it in a database copy sent to a Node. Restore the same secret alongside the corresponding databases on a replacement services host. Startup requires both the secret and the active key. Unencrypted development data must be reset.

To replace the deployment secret, stop the IdP, take a consistent backup and run `cargo run -p idp-server --bin rewrap-signing-keys -- /path/to/data`. The IdP and unified container images include it as `/app/rewrap-signing-keys`. Back up the new secret. If interrupted, rerun the command with the staged file intact. Rewrapping preserves the issuer key and sessions.

If someone may have the deployment secret, replace it and then rotate the issuer key in Management. Replacing the secret alone does not protect the issuer key. KV history keeps records encrypted with the old secret, so the old secret still opens any database copy, including one made later. Keep this order: a key created before the replacement is also stored under the old secret. Rotation signs everyone out.

If the secret is lost, first try to restore a matching database and secret backup. Without one, stop the IdP, take a consistent backup and run:

```sh
cargo run -p idp-server --bin rewrap-signing-keys -- --replace-lost-secret /path/to/data
```

This creates a new secret and issuer key and removes the unreadable records. Everyone must sign in again. Accounts, Clients and grants do not change. The command refuses to run if the current secret still works. If interrupted, rerun it. For a separate deployment, also stop the identity database and add `--identity-database /path/to/identity.redb`. If the IdP configuration sets `key_namespace`, pass the same value with `--key-namespace`.

For an IdP that uses a Node, stop the IdP, keep the Node running and pass `--config /path/to/idp.yaml` instead of the data directory to either command.

Rotation from Management also invalidates all existing tokens immediately. It stages the replacement in KV, switches public trust in one SQL transaction, then deletes the old private key. A retry finishes interrupted cleanup.

Access JWT verification uses trusted issuer public keys and signed claims, not records for the User, Client, or authentication root. A verifier with a trusted JWKS snapshot can check a JWT without contacting the issuer. The OAuth token endpoint still checks current Principal, Client, and grant state before it issues or refreshes tokens. Resource and Device authorization remain separate. An actor header or authenticated transport endpoint does not prove API identity.

## Grants during partitions

Consume authorization codes and rotate refresh tokens atomically and durably on the executing Node. Local concurrent requests have one winner, including after reopen.

Only the issuer can consume grants or issue replacements. Joined Storage requires current issuer keys and denies access when it cannot obtain them. Raw codes, raw tokens, password verifiers, and private keys are never synchronization payloads.

## Devices and replication

Device owns Installation-level Device records. Storage owns Resource Selection and drives native replication for approved Devices. See the [native replication lifecycle](../../storage-server/REPLICATION.md).
