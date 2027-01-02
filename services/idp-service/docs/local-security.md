# IdP security invariants

These invariants guide implementation and review. They are not a claim of full-system acceptance. See [IdP design](design.md) for scope and [the IdP OpenAPI contract](../../../openapi/idp.json) for wire details.

## Administration and permissions

Bind each authenticated administrative request to the verified actor, service audience, action, and target. Application-scoped requests must also match the actor's Client Application. Evaluate permissions before mutation; missing policy and evaluation errors deny.

Bundled composition may use local Management and IdP service interfaces without HTTP self-calls. Independent deployment uses authenticated HTTPS relationships. IdP never opens Management or Device repositories. Management authorizes administration but does not own Device records.

The IdP active-User check denies blocked or missing Users and failed status lookups. The local interface and authenticated HTTP route use the same check. This check does not change access token verification or User profile lookups.

Client registration and Application creation require their exact Installation permissions. Application-scoped administration, authentication, and consent do not imply Installation authority. Existing Installations need explicit policy grants; startup must not invent an all-User grant or silently backfill permissions.

## Signers and tokens

Only the issuing authority installs or rotates issuer keys. The private key must match the active public key. Missing private material fails closed. Device approval and endpoint approval are separate. Rotation withdraws the previous key immediately and invalidates its access, ID and refresh tokens.

JWKS contains public issuer keys only. Keep private signers, entity master keys, derived private keys, password verifiers, Client secret verifiers, and raw grant credentials out of public responses. Readable private keys and raw grant credentials never reach a Node.

Access, ID, and refresh tokens have different uses. Validate access JWTs against trusted issuer keys. Require the expected algorithm, issuer, audience, purpose, and validity interval. Take the subject, Application, and scopes from signed claims. The API owner still checks current Resource, Device, and Management authorization as applicable.

Issuance and refresh check current User, Client, and grant state. Blocking a User, disabling a Client, or changing its Application does not change an unexpired access JWT. Learning that an issuer key was withdrawn can deny a token before expiry. Services must check current issuer trust and fail closed when it is unavailable. ID and refresh tokens are not access tokens.

## Grants and reconnect

Store grant hashes rather than raw authorization codes or refresh tokens. Consume and rotate them in durable local transactions. Recheck Client, redirect/PKCE, scope, Principal, signer, and signature evidence before issuance or consumption.

Sync must not erase the evidence that a grant was used or revoked. See [concurrent changes](#concurrent-changes).

## Local sign-in verifiers

Each User has at most one local password verifier. User creation also creates the User root metadata that sign-in requires, without creating private User key material. Reset replaces that verifier in the current row. It does not erase the local database history. Every full Node holds the verifier and its history.

The management app requires a valid email address on the User record before it can request a password reset. This address identifies the User for manual handoff only. An authorized administrator sets the new password through the IdP and shares it securely with the User. The IdP does not send email or generate a reset link.

Only confidential OAuth Clients that use `client_secret_basic` or `client_secret_post` have a local secret verifier. The Client record has a non-secret revision, and the verifier must match it. After a Node learns of a new secret, the old one does not work there.

## Sync between Nodes

Each Node without a Sync Rule holds all accounts, the policy and the encrypted issuer keys, and syncs them with the other Nodes of that kind. The services contain no sync code. They see the result in their stores. The [data Node guide](../../data-node/README.md#accounts-and-keys-on-nodes) describes the exchange.

- **Receivers.** Before each frame and each write, the Node checks that the authenticated peer is a member, that both Nodes have no rule, and that the group did not change. A Node with a rule gets no frame and no hint about the accounts.
- **Trust.** A full Node is trusted with every account. It holds password hashes, Client secret hashes and hashes of grants, and it can change all of them, and the policy, for the whole Installation. History is not signed. Approve a full Node only as you approve an administrator.
- **Issuer keys.** A Node stores and sends only records that the IdP encrypted. `idp-signing.secret` stays with the services. A Node without the secret cannot sign a token, but it can replace or delete a record. The IdP then fails closed, because a record must decrypt and must match the active public key.

### Concurrent changes

Two Nodes can change the same record before they sync, for example during a network partition after the services moved. Each Node settles such a conflict with the same rule, so all Nodes get the same result without another exchange. Until then the services refuse the record, because they check security records for conflicts before they use them.

| Changed on both Nodes                                     | Result                                                                                    |
| --------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| A refresh token or authorization code was used or revoked | It stays used or revoked. The earliest time wins                                          |
| A record was deleted, and changed on the other Node       | It stays deleted                                                                          |
| A User was blocked on one Node                            | The User stays blocked                                                                    |
| An expiry time                                            | The earliest time wins                                                                    |
| Two passwords for one User                                | Neither password works. An administrator sets a new one                                   |
| Two secrets for one Client                                | Neither secret works. An administrator sets a new one                                     |
| Lists of a Client, such as redirect URIs, scopes, grants  | Only entries that both Nodes have                                                         |
| The same user name for two new Users                      | The newer account stays. The other account is deleted                                     |
| The same email address for two Users                      | The address signs in only a single User who verified it. Otherwise both use the user name |
| Two issuer key rotations                                  | One new key stays active. Tokens that the other key signed stop working                   |
| Two first setups of the policy                            | One setup stays. The operator of the other one gets no Installation permission            |

A role that one Node gives while the other Node removes it from the same User follows the history of that row: a removal of the row that the other Node changed wins, and a new row stays. Check the roles after a partition.

A database copy from before a deletion, a revocation or a use cannot revive the record, because the history of the change wins over the older state.

### Limits

- Two IdPs that run at the same time on Nodes that do not reach each other can each accept the same refresh token or authorization code once. Point the services at one Node only.
- A change that did not leave a Node before it failed is lost. This includes a revocation. The Devices page and `data-node status` show whether a Node missed changes, but each Node reports about itself.
- A removed Node, or a Node that becomes limited and lies about the deletion, can keep what it had: accounts, password hashes and encrypted keys. Removal signs nobody out and changes no password.
- KV history keeps old encrypted records. If someone got the deployment secret and a copy of the store, replace the secret and then rotate the issuer key.

## Retained state and recovery

Persist the bindings required for offline restart. Missing or contradictory retained evidence fails closed. Do not delete journals, append random permission identities, replace signers, or infer missing setup modes during startup.

The SQL Database generates UUIDv7 Logical Row identities. A predetermined User subject remains a public domain identifier, separate from the generated row identity. Replicas retain the generated row identity. This schema requires a fresh store; it does not upgrade existing IdP stores.

Unsupported retained state requires an explicit supported recovery or a deliberate fresh root. A restart is not a migration, and a permission-schema change is not proof that older Installations were upgraded safely.

## Qualification boundary

Repository tests can prove local transaction, replay, reopen, and permission behavior without proving OS secure stores, rendered applications, WAN partitions, or multi-Device target behavior. GitHub Actions records browser and runtime results for each tested commit. Do not present a past run as current evidence.
