# Product goal

## Vision

A User must be able to keep application data on their Devices, work without a network, and synchronize through infrastructure they control. Identity and authorization must not require a permanent connection to a central authority.

The first product path is deliberately small: one encrypted password vault, one User, one Application, and two Devices. SQL synchronization and Device administration must work for this path before the platform expands into more resource types and SDKs.

This file contains target outcomes. [README](../README.md#current-status) records current support.

## North-star workflow

1. A User creates an encrypted vault on Device A.
2. The password-manager reference application reads and writes that vault without an account or network.
3. The User signs in to their Sync Server with OIDC.
4. The Sync Server authenticates the User and Application. Password Manager automatically synchronizes encrypted history through Storage. The server does not receive the vault master password.
5. The User signs in from another browser and can unlock the restored vault with its existing password.
6. For native replication, an authorized User approves Devices and selects the vault Resource for placement. Native replicas converge after reconnect.
7. Revoking a Device prevents later native replication when the revocation is learned. Revocation does not transfer Resource ownership or promise remote erasure.
8. The owner shares the encrypted vault with another User in the same Application through a Storage Resource Grant. The member signs in to access the shared vault and can write only if their member role permits it. Revoking the grant blocks later access when Storage learns of it.

A Sync Server is a Node that exposes HTTPS identity, policy, Device, and Storage APIs. It is an operational role, not a separate authority in the domain model.

Storage supports cross-User grants for SQL. The [Password Manager README](../apps/password-manager/README.md#shared-vaults) describes the application flow and its qualification limits. The Storage process scenario does not qualify the application flow.

## Domain rules

- Resources belong to a `(User subject, Application)` namespace.
- A Device is an approved Installation endpoint, not a User-owned data principal.
- One Device may hold authorized replicas for several Users and Applications.
- Selection states which Resource should have a replica on which Device.
- Management permissions authorize administration. Device service owns Device records. Storage owns Resource catalogs, Resource Grants, and access.
- OIDC authenticates API access. It does not replace Device approval or Selection.
- Local vault encryption is separate from OIDC. A bearer token is not a vault decryption key.

See [architecture](architecture.md).

## Milestones

### M1 — Canonical foundation

- One canonical checkout and reproducible CI.
- One product goal, architecture, glossary, and current-status view.
- No manual synchronization with sibling source repositories.

### M2 — Single-Node encrypted synchronization

- The reference application performs local encrypted CRUD without identity.
- OIDC sign-in and Storage SQL work against the local backend.
- Password Manager can synchronize its encrypted vault automatically to the Sync Server.
- Restart retains local and server state.
- Real-backend tests inspect remote ciphertext and prove that plaintext vault secrets are not stored there.

### M3 — Two-Device offline use and administration

- The shared Installation Device model replaces legacy User-owned Device transfer behavior.
- A second Device receives the selected vault through the supported synchronization path.
- Both Devices edit offline and converge after reconnection.
- Device revocation, deselection, and User/resource administration have explicit tested behavior.
- Restart and offline authorization use retained trusted state.

### M4 — Additional resource and client support

- Filesystem synchronization and Full/Passthrough residency complete their own end-to-end scenarios.
- KV and mesh packages receive supported, tested public contracts where needed.
- Browser and native support claims name their tested platforms.
- Packages are published only after their API, artifact, migration, and support policies are explicit.

M4 does not block M2 or M3.

## Non-goals for the first complete workflow

- A production-qualified password manager or broad password-manager feature set.
- Application-only data with no User namespace.
- Folder ACLs or Unix-style file grants.
- Immediate global revocation or guaranteed remote deletion.
- Durable replay, transparent multihop resource synchronization, or automatic bidirectional real-time delivery.
- Support for every resource type, browser, desktop platform, and npm package at once.
- Compatibility with every historical development format. Persisted-data and protocol compatibility require an explicit decision per change.

## Completion rule

A milestone is complete only when its user workflow passes through the public application and service contracts on a clean checkout. Unit tests, mounted routes, generated clients, and design documents alone do not complete a milestone.
