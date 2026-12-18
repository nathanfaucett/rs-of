# Storage API behavior

Exact routes, payloads, status codes, and error schemas belong to OpenAPI: [Storage](../../../openapi/storage.json), [Device](../../../openapi/device.json), [Management](../../../openapi/management.json), and [IdP](../../../openapi/idp.json). This document retains behavior that callers must not infer from schemas alone.

## Namespaces and catalogs

The Storage namespace is `(verified User subject, verified Application)`. OAuth Clients of the same Application share that User's Resources. A Resource Grant permits discovery and access by another User in the same Application without changing the owner namespace. A grant does not confer access across Applications. Storage tokens authorize their exact audience and `read`/`write` actions; they do not authorize mesh replication.

Database and filesystem identities are stable and kind-specific. Display names are optional and non-unique. Unknown, deleted, wrong-kind, and wrong-namespace Resources do not grant access.

Ordinary creation adds a new Resource even when a Resource of the same kind has the same name. Ensure instead uses an explicit identity: a SQL creation key or a filesystem name.

Filesystem ensure-by-name requires write access and a non-empty exact name. It creates a Resource only if there is no live match in the verified namespace. One match returns its existing ID. Multiple matches are a conflict. Matching is case-sensitive and does not trim the name. Concurrent ensures on the same Storage runtime share its catalog mutation lock. This does not enforce name uniqueness for ordinary creation or across Nodes.

Resource deletion creates a Tombstone and removes local runtime/catalog availability. It does not guarantee immediate removal of every physical or offline copy. Deselection is a separate desired-replication operation. Full/Passthrough Residency is local filesystem policy, not Selection, Resource ownership, or proof of content availability.

## Resource grants

Grant requests use a token for the Resource kind and Application. The owner can set, list, or revoke grants on a live Resource. The caller-scoped grant list includes grants on Resources the caller owns and grants made to the caller. It does not show other members of a shared Resource. An unknown Resource and a Resource outside the caller's authorized namespace have the same denial.

An owner creates a grant in the pending state. The member submits its public key to make it keyed. The owner submits the wrapped vault key to make it ready, and the member accepts it to make it claimed. Claim does not replace either key or change the role. The role applies before and after claim. Claim requires a Storage write action even if the grant role is read-only. Storage decodes the padded Base64 transport encoding and treats the key bytes as opaque. Revocation deletes the grant; a later claim cannot recreate it. A learned grant removal or Resource Tombstone blocks later access at the next check. It does not erase copies already delivered or transfer ownership.

## Explicit database creation

Database creation and creation-key lookup use the verified User/Application namespace, not the serving Device or its Selection. Database ensure is explicit creation or reopen; authentication and metadata reads do not provision a database. A stable creation key identifies a logical Resource within the verified subject/Application namespace. Retrying the same key converges on the same derived Resource identity; changing it deliberately selects a different identity.

The current identity derivation uses UUIDv5 over the verified subject, canonical Application ID, and creation key. A read-only creation-key lookup returns only an existing live Resource in that namespace. An initializing Resource is unavailable, not absent. The lookup does not open or create a copy. Names remain non-unique labels. Disconnected Nodes can derive the same identity without global create serialization or globally ordered writes.

Initialization publishes valid existing database content before exposure. Interrupted fresh initialization can resume from durable intent. Missing or corrupt acknowledged content is an error, never a reason to create an empty replacement. A learned Tombstone permanently consumes that identity; recreation requires a new key. Local-copy fences remain distinct from unknown Resource lookups.

## Access by Resource ID

SQL, KV, and filesystem requests by Resource ID resolve a live Resource for the owner or a member in the verified Application. The token must permit the requested action. A read-only grant also blocks writes; a read-write grant does not add actions missing from the token. Requests use the owner's namespace and local copy. Unknown Resources and Resources outside the caller's access have the same lookup result. Only the owner can delete a Resource or change its local Residency. Creation-key lookup does not discover shared Resources.

With the required token actions, a read-only member can Pull over the SQL WebSocket but cannot write. The filesystem WebSocket requires read access for downloads and both read and write access for metadata exchange and uploads. See [synchronization](sync-architecture.md) for session checks.

## SQL batch transactions

One SQL HTTP batch executes its statements in order in one server-owned transaction. The server validates the supported statement shapes and required permissions before execution. It commits only after all statements, result validation, and limits succeed; otherwise it rolls back. There are no client transaction handles or automatic mutation replay.

SELECT requires `read`; DDL and mutations require `write`; INSERT/UPDATE/DELETE with RETURNING require both. Mixed batches need every required action. The endpoint is a bounded CRUD contract, not unrestricted SQL hosting. Joins, subqueries, aggregates, computed projections, and unsupported DDL are rejected rather than silently approximated.

Current wire bounds include a 256 KiB request body, 1–32 statements, 16 KiB SQL per statement, 128 parameters per statement, 1,000 returned rows, and 1 MiB serialized results. Native read/scan budgets also apply, including for small or empty projected results. Limit failure aborts the whole batch rather than truncating a snapshot.

Authorization and namespace are rechecked around transaction admission and response publication without holding an owner transaction across identity or network calls. Denial after commit can suppress the response but cannot undo committed work. Client timeout or cancellation after send is not proof of rollback; reconcile before retrying.

## Device target and current behavior

Catalog listings include live Resources shared with the selected subject in the Application. Shared entries identify the owner and the member role. Grant revocation removes the shared entry from later listings. Select a shared Resource under its owner subject: native replication requires Device approval and Selection, not a grant copy on independent Nodes.

The target Device context owns Device records and configuration. Management only authorizes administration. Selection maps a Resource to an Installation-level Device and can serve multiple permitted User/Application namespaces on that Device.

Current Device contracts have no User owner, transfer, cleanup, or Device-owned Selection behavior. Storage owns SQL, KV, and filesystem Selection through its generated API and clients. It checks Management permission, approved Device configuration, and the exact User/Application/Resource-kind/Resource-ID tuple independently. Callers use the generated kind-tagged contract, with no legacy alias. SQL and KV Selection state remains in separate tables; filesystem Selection uses a third table, so existing Selection state needs no data migration. The Management app shows desired Selection separately from Resource access, local Residency, and Replica readiness. Focused acceptance covers connected-peer filesystem metadata exchange under current Storage Selection; broader filesystem synchronization and readiness reporting are not qualified. Device revocation never transfers Resource ownership or remotely erases copies. See [Storage design](design.md).
