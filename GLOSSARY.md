# Shared domain

Canonical vocabulary for offline-first applications, direct sync, and the Installation. Ownership rules live in [target architecture](docs/architecture.md); protocol and implementation details live in the relevant topic documents.

## Language

**Direct Sync**:
Synchronization of one application's stores between the Devices of its Device Group. It does not use an Installation.

**Server Sync**:
Synchronization of an application's store with a Resource on a Sync Server.

**Device Group**:
A set of Devices that trust each other and sync. Each application has its own group on a User's Devices. An Installation has one group of Nodes.

**Sync Rule**:
What a Device gets from its group. Without a rule, it gets everything.

**Room**:
The meeting place in which the Devices of an application's Device Group find each other. Presence in a Room is not membership.

**Installation**:
The top-level identity and policy boundary containing Users, Applications, Devices, permissions, and Resources.

**Node**:
A process that holds Installation data and syncs it with other Nodes. In the target, it runs no services. Unified can host services and a Node together. The standalone data Node runs without them.

**Sync Server**:
The public services of an Installation, as an application sees them.

**Local host**:
An optional desktop program that runs the services and a Node on a User's computer.

**User**:
A human or service identity registered with the IdP.

**Application**:
A logical group of OAuth Clients whose Users share a Resource namespace.

**OAuth Client**:
A concrete web, native, or machine integration for an Application.
_Avoid_: Application when referring to a concrete client registration

**Principal**:
The authenticated actor in a request: a User, OAuth Client, or service identity.

**Credential**:
A secret or public-key method for authenticating a User. Credentials are local to the IdP and are not Resource data.

**Token**:
A credential issued by the IdP for API identity and action constraints. A Token alone does not make a Device a member of the Installation's group.

**Node Signer**:
The current per-Node token-signing identity. The target replaces it with one issuer key for the Installation.
_Avoid_: Replica Signer

**Role**:
A named collection of Permissions.

**Permission**:
An atomic action that Management can grant to a Principal for a target.

**Assignment**:
A grant of a Role to a Principal for a target.

**Device**:
A member of a Device Group, identified by its public key. A Device in one group is not a member of another.

**Endpoint**:
A uniquely identified network participant. Endpoint identity alone does not establish membership or Resource access.

**Resource**:
A SQL database, KV store, or filesystem with a stable, kind-specific identity in one `(User subject, Application)` namespace.

**Resource Member**:
A User other than the owner who has a Resource Grant for that Resource in the same Application.

**Resource Grant**:
The owner's grant of access to one Resource for one Resource Member. It does not transfer ownership.

**Member Role**:
The access limit of a Resource Grant: read-only permits reads; read-write permits reads and writes.

**Replica**:
A Device-local copy of a Resource.

**Selection**:
The current per-Resource replication setting for a Node. The target replaces it with a Sync Rule.

**Residency**:
A Device-local choice about retained content: Full retains metadata and content; Passthrough retains metadata and reads content from an authorized Full provider.

**Tombstone**:
A synchronized deletion record that prevents an older replica from restoring deleted state.

## Database (`ofdb`)

**Database**:
The public control handle for storage lifecycle, hosting, and synchronization.

**Client**:
The public query handle for reads, writes, and explicit transactions.

**Logical Row**:
A SQL row with stable identity independent of its physical history.

**Generation**:
A retained identity for one KV value lifecycle, including deletion and later recreation.

## File System (`offs`)

**File System**:
Local-first replicated storage of paths, file metadata, and content.

**File Entry**:
Metadata for one path, including its stable file identity and content revision.

**Content Revision**:
The identity of one file metadata/content version.

## Endpoint Mesh (`ofnet`)

**Peer**:
An Endpoint known to another Endpoint as a possible mesh neighbor.

**Mesh**:
The peer relationships through which Endpoints communicate, including relayed communication.

**Broadcast**:
A message intended for every Endpoint in the Mesh.

**Direct Message**:
A message intended for one identified Endpoint, whether reached directly or through relays.

**Byte Stream**:
An ordered flow of bytes between two Endpoints without mesh message interpretation.
