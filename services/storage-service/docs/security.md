# Storage security invariants

These are required protections for current review and target implementation. They are not a blanket statement that every deployment or application flow is qualified. See [Storage design](design.md) for ownership and migration status.

## Identity and Resource access

Derive the `(User subject, Application)` namespace from verified access JWT claims. Check token signature, issuer, audience, purpose, validity interval, and exact `read`/`write` action. A Client registration change does not move an existing token to another namespace. Never accept a caller-supplied owner, actor header, or Application override as identity evidence.

For access by Resource ID, resolve the live Resource in the verified Application. Require the owner or that caller's own Resource Grant. Permit only actions allowed by the token and, for members, by the member role. Do not disclose Resource existence to a non-member or expose another member's grant to a member. Treat wrapped keys as opaque; Storage does not unwrap them or validate their cryptographic content.

Endpoint keys identify transport peers, not Users or Resources. Device approval, endpoint allowlisting, pairing, catalog discovery, and Resource Selection are separate from Resource access. Management authorizes administration but does not own Device records.

Do not trust handshake claims about Device approval, endpoint identity, Selection, or Resource namespaces. Resolve the authenticated peer through current trusted Device state and validate the Resource through Storage's catalog and namespace rules.

## Execution and reconnect

Authorize at the actual read, send, receive, import, and apply boundaries, not only during connection admission. Recheck after waits that can learn new policy. Failed local evaluation denies without mutation.

Both peers evaluate their own trusted state. Existing connections receive no exemption. An admitted operation may finish; newly learned denial blocks later work. No freshness timer or live central authorization call substitutes for durable local trust and execution checks.

Preserve owner protocol integrity, atomic apply, earlier valid progress, actionable rejection, and cancellation cleanup. Network waits must not hold database write transactions. SQL text, parameters, results, tokens, private keys, and owner error details must not enter logs or redacted client failures.

## Revocation and local copies

Selection starts as desired replication state and never changes the Resource namespace. Deselection and managed local cleanup are not logical Resource deletion. Tombstones prevent deleted state from returning when stale peers reconnect.

When Storage learns that a grant was revoked or a Resource was deleted, the next access check denies later work, including on open sessions. Grant revocation does not change the owner or Selection and does not erase copies already delivered. It is not immediate global revocation.

Device revocation prevents later authorized work when learned. It does not transfer Resource ownership, guarantee immediate global blocking, or remotely erase existing copies. Device owner/transfer and Device-owned Selection contracts are removed. Storage-owned SQL, KV, and filesystem Selection checks Management permission, approved Device configuration, and the exact User/Application/Resource-kind/Resource-ID tuple independently. Focused tests cover CRUD authorization, connected-peer SQL/KV replication, forged handshake claims, local filesystem namespace/deselection boundaries, and connected-peer filesystem metadata exchange under current Storage Selection. Broader filesystem synchronization, offline convergence, and complete revocation remain unqualified.

## ofdb and transport boundaries

Consume only public `ofdb-sql` and `ofdb-kv` facades in the target: `Database` for lifecycle/synchronization and `Client` for queries/transactions. Do not build service authorization on internal engine transactions or redb APIs. The current dependency migration is incomplete.

Filesystem metadata completion is not proof of Full-content backup. Passthrough reads require a currently authorized Full peer. WebSocket attachment is not proof of a completed owner exchange, durable replica identity, or backup.

## Evidence boundary

Focused tests do not qualify WAN behavior, real OS credential stores, rendered applications, every crash point, offline convergence, or complete revocation. Ticket 07 tests cover connected-peer SQL for multiple Users on one Device only. GitHub Actions records results for each tested commit. Do not present a past run as current evidence.
