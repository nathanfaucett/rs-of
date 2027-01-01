# Product goal

## Vision

A developer must be able to build a robust offline-first application with the `of` SDK alone. A User must be able to keep application data on their devices, work without a network, and sync those devices directly with each other. Neither needs to run a server or create an account.

A server is an addition, not a requirement. An Installation adds accounts, sharing, sync between devices that are not online together, and a UI to manage Users, Applications, and Storage.

The first product path is deliberately small: one encrypted password vault, one User, one Application, and two devices. Local use and direct sync must work for this path before server sync, and both before the platform expands into more resource types and SDKs.

This file contains target outcomes. [README](../README.md#current-status) records current support.

## North-star workflow

1. A developer adds the SDK to an application and stores its records, files, and settings locally.
2. A User creates an encrypted vault on device A. The application reads and writes it without an account or network.
3. The User pairs device B with an invitation and approves it. The vault syncs directly between the devices. The User can unlock it on device B with its existing password.
4. Both devices edit offline and converge when they are next online together.
5. Removing a paired device stops later direct sync with it.

The User can then add a server:

6. The User signs in to a Sync Server with OIDC, unlocks the local vault, and selects **Settings → Sync and devices → Link vault to account**. Linking authorizes upload for that vault. The SDK then syncs encrypted history through Storage. The vault master password stays on the device.
7. The User signs in from a clean browser and unlocks the restored vault, even when no other device is online.
8. An administrator manages Users, Applications, and Storage in the Management UI.

## Share a vault in a later workflow

The owner grants another User in the same Application access to the encrypted vault. The owner supplies a protected vault key for the member. The member signs in and unlocks the vault with their own master password. Their member role controls write access. Revoking the grant blocks later access when Storage learns of it.

See the [shared vault guide](../apps/password-manager/README.md#shared-vaults) for the current application flow and its limits.

## Domain rules

For every application:

- Local stores work without an account, a network, or a server.
- A User adds a trusted device once, for one application. The application's other devices then trust it. This does not need an Installation.
- A new device gets everything by default.
- Local vault encryption is separate from OIDC. A bearer token is not a vault decryption key.

For an Installation:

- Resources belong to a `(User subject, Application)` namespace.
- Storage accepts identity only from tokens that the Installation's IdP signed.
- Nodes follow the same device protocol as applications. A Sync Rule can limit a Node to chosen Applications and Users.
- Nodes only hold and sync data. Services hold no data and connect to a Node.
- A Node without a rule holds everything, including accounts and encrypted signing keys.
- Management owns administrative authorization. Device owns the Node group. Storage owns Resource catalogs, Resource Grants, and access.
- OIDC authenticates API access. It does not add a Node to the group.

See [architecture](architecture.md).

## Milestones

### M1 — Canonical foundation

- One canonical checkout and reproducible CI.
- One product goal, architecture, glossary, and current-status view.
- No manual synchronization with sibling source repositories.

### M2 — Offline applications and direct sync

- The SDK provides local SQL, KV, and File System stores and owns direct sync. The reference applications contain no transport, retry, or pairing protocol code.
- A guide takes a developer from an empty project to an application that syncs two devices.
- The password vault works without identity. Two paired devices edit it offline and converge after reconnection.
- A third device needs one pairing, not one for each existing device.
- Restart retains local data and the Device Group. Removing a paired device has tested behavior.
- Direct sync works between devices on different networks where those networks permit it. The application reports when they do not.

### M3 — Server sync and management

- After explicit linking, the encrypted vault syncs automatically to the Sync Server. The same User can restore it in a clean browser and unlock it with the vault master password.
- Restart retains local and server state.
- Real-backend tests inspect remote ciphertext and prove that plaintext vault secrets are not stored there.
- An administrator can set up an Installation and manage Users, Applications, and Storage in the Management UI, without a desktop program.

### M4 — Additional resource and client support

- Node replication completes its own end-to-end scenarios: adding and removing Nodes, Sync Rules, narrowing, moving the services to another Node, and offline convergence.
- A restarted Node syncs from its own trusted state, without the services.
- Filesystem Full/Passthrough Residency completes its own end-to-end scenarios.
- A Local host can run the services and a Node on a User's computer.
- KV and mesh packages receive supported, tested public contracts where needed.
- Browser and native support claims name their tested platforms.
- Packages are published only after their API, artifact, migration, and support policies are explicit.

M4 does not block M2 or M3.

## Non-goals for the first complete workflow

- A production-qualified password manager or broad password-manager feature set.
- Server Resources with no User namespace.
- A desktop program that hosts the Installation services.
- Direct sync to a device that is offline. Server sync covers this case.
- Folder ACLs or Unix-style file grants.
- Immediate global revocation or guaranteed remote deletion.
- Durable replay, transparent multihop resource synchronization, or automatic bidirectional real-time delivery.
- Support for every resource type, browser, desktop platform, and npm package at once.
- Compatibility with every historical development format. Persisted-data and protocol compatibility require an explicit decision per change.

## Completion rule

A milestone is complete only when its user workflow passes through the public application and service contracts on a clean checkout. Unit tests, mounted routes, generated clients, and design documents alone do not complete a milestone.
