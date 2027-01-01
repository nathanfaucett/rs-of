# Target architecture

This document defines the target composition and ownership. Current support and qualification are in [README](../README.md#current-status).

## Priorities

`of` is a toolkit for offline-first applications. Its parts have this order of importance:

1. **Application SDK.** An application gets local SQL, KV, and File System storage that works without an account, a network, or a server.
2. **Direct sync.** A User pairs their devices, and the application's data syncs between them. The application developer and the User do not need to run a server.
3. **Server sync.** An Installation adds accounts, sharing, and sync between devices that are not online together. An administrator manages it through a web UI.
4. **Local host.** A desktop program can run the same services and a Node on a User's computer. This is optional.

Each layer works without the layers below it in this list. An application must not need a server to store data or to sync directly. No layer may depend on a Local host.

## How the parts fit

```text
Application (web, extension, desktop, or mobile)
  |-- SDK
  |     |-- local stores: SQL, KV, File System
  |     |-- direct sync ------ peer to peer ------> same application on a paired device
  |     |                      (a signaling server introduces the two)
  |     +-- server sync ------ IdP-signed JWT ----> Installation services
  +-- own schema, validation, encryption, consent, and UI

Installation
  |-- services: IdP, Management, Device, Storage (one public address, no data)
  |     +-- administered through the Management UI
  +-- Nodes: hold the data and sync it with each other
```

## Application SDK: `packages/`

The SDK is the main product interface. An application can choose any of its parts:

- **Local stores.** The application opens SQL, KV, and File System stores by name. Opening a store does not wait for sign-in, discovery, or a peer.
- **Direct sync.** The SDK owns device identity, its application's Device Group, connections, retries, and coordination between tabs.
- **Server sync.** The SDK owns sign-in, token renewal, scoped Storage access, scheduling, and retries.

The application selects which stores sync. It owns its data format, validation, encryption, and User consent. It does not implement transport or reconciliation. Both sync paths use the same open stores and the same history, so an application can start with local data and add either path later.

The SDK provides working defaults. A small application must be able to add direct sync by naming its stores and showing the pairing UI.

[Password Manager](../apps/password-manager/README.md) and [Logger](../apps/logger/README.md) are the reference applications. If they need their own sync plumbing, the SDK is incomplete.

An application can use Tauri as its desktop or mobile shell. The shell packages that application. It does not host services or a Node.

## Devices

There is one way to handle devices: add a trusted device and decide what syncs to it.

- A **Device Group** is a set of devices that trust each other. Each application has its own group on a User's devices. An Installation has one group of Nodes.
- One approval makes a device trusted by the whole group. Removal spreads in the same way and affects only that device. A removed device gets nothing new and keeps the data it has.
- A device gets **everything** by default, including data created later. A **Sync Rule** can limit a Node to chosen Applications and Users.

Both kinds of group follow one protocol. The group is a small SQL database that its members sync with the same history exchange as other stores. The protocol does not depend on the transport.

|                      | Application group                 | Node group                            |
| -------------------- | --------------------------------- | ------------------------------------- |
| Who adds and removes | Any member                        | A User with the admin permission      |
| Everything means     | Every store the application syncs | All data, including accounts and keys |
| Owner                | SDK                               | Device service                        |

A device in one group is not a member of another. An application reaches an Installation by signing in, not by pairing.

## Networking and synchronization

| Path                 | Use                                                   | Trust                                                | Needs                                                         |
| -------------------- | ----------------------------------------------------- | ---------------------------------------------------- | ------------------------------------------------------------- |
| **Direct sync**      | A User's devices sync with each other.                | Membership in the application's Device Group         | Both devices online, and a signaling server to introduce them |
| **Server sync**      | Accounts, sharing, and devices that are online apart. | A JWT signed by the Installation's IdP.              | Reachable services                                            |
| **Node replication** | Optional. Nodes of an Installation keep copies.       | Membership in the Node group, limited by a Sync Rule | Two Nodes online                                              |

### Direct sync

Devices in one Room find each other through a signaling server, then connect to each other. A Room ID or presence in a Room does not grant access. Each device checks the group before it sends or applies data.

The signaling server only lets peers meet and exchange setup messages. It has no accounts, trust decisions, or access policy, and application data does not pass through it. The User can replace the default server.

Direct sync does not use an Installation, the IdP, or Storage. It cannot deliver data while the other device is offline. See [direct peer transport](../packages/sdk/direct-peer-transport.md).

### Server sync

The User signs in and agrees to upload a store. The SDK then syncs that store with a Resource in Storage. Local work continues when the services cannot be reached. An application can encrypt data before it reaches a store, so that Storage holds only ciphertext. A token is not a decryption key.

### Node replication

Nodes of one Installation sync their data over `ofnet`. Applications do not take part in this and do not need it. An `ofnet` connection or allowlist entry does not grant membership in the Node group.

### Shared rules

- Persistence owners reconcile history. Transports carry frames and do not interpret them.
- Committed progress can survive a later failed session.
- Local commit notifications are not durable remote replay.
- Mesh forwarding does not provide transparent multihop SQL, KV, or File System sync.

For the current interfaces, see [Build an offline-first app](../packages/sdk/offline-app.md) and [persistence synchronization levels](persistence-sync.md).

## Installation services: `services/`

An **Installation** contains Users, Applications, OAuth Clients, Devices, permissions, and Resources. Its **services** handle requests, and its **Nodes** hold the data. The services exist to give applications a trusted server to sync with and to give administrators control of it.

- **IdP** authenticates Users and OAuth Clients and signs the tokens that the other services trust.
- **Management** authorizes administration through roles, permissions, and assignments.
- **Device** adds and removes Nodes and sets their Sync Rules.
- **Storage** owns Resources, access to them, and server sync.

Their HTTP contracts live in `openapi/`. `unified-server` runs them in one process. Composition does not merge their ownership.

### Management UI: `apps/management`

A web application for setting up an Installation and for managing Users, Applications, Storage, and Nodes. It uses the same public contracts as any other client and does not replace service authorization. It works with any reachable Installation and does not need a desktop program.

### Nodes

A Node stores SQL, KV, and File System data and syncs it with the other Nodes. All Installation state is data on a Node: accounts, roles, signing keys, Resource catalogs, and application data. A Node runs no services, signs no tokens, and has no public address. It checks the Node group and Sync Rules itself, so it can sync while the services are offline.

Services keep no data of their own. They connect to one Node and do not know whether others exist. If that Node fails, an operator points the services to another Node that holds everything.

A Node without a Sync Rule holds everything, including password hashes and signing keys. The IdP encrypts signing keys with a secret that only the services have, so a Node cannot read them. A Node with a rule holds only matching application data and never receives accounts or keys. When a rule is narrowed, the Node deletes data outside it only after another Node confirms that it has a copy.

Removing a Node stops sync with it and does not affect other Nodes or signed-in Users. An administrator can rotate the issuer key if the services secret may be exposed. Rotation creates a new key and deletes the old one at once, so everyone signs in again.

### Local host

A Local host is a desktop program, currently a Tauri host, that runs the services and a Node on a User's computer. It adds local HTTPS, process lifecycle, and data-root controls. It adds no contract that a cloud or self-hosted Installation lacks. `unified-server` does the same in one server process.

### Context ownership

| Context    | Owns                                                                      | Does not own                                              |
| ---------- | ------------------------------------------------------------------------- | --------------------------------------------------------- |
| SDK        | Application Device Groups, client sessions, sync scheduling               | Application data formats, consent, Resource authorization |
| IdP        | Identity, credentials, Applications, OAuth Clients, grants, signing trust | Node group, Resource catalogs, Management assignments     |
| Management | Roles, permissions, assignments, administrative authorization             | User lifecycle, Resource content                          |
| Device     | The Node group and its Sync Rules                                         | Application Device Groups, Resources, role definitions    |
| Storage    | Resource catalogs, namespaces, grants, access, server sync                | OAuth identity, role assignments, Node replication        |
| Node       | Stored data, replication between Nodes                                    | Identity, tokens, public APIs, access decisions for Users |

### Identity and access

These checks apply to an Installation. They do not apply to direct sync.

1. **Identity.** Storage trusts only JWTs signed with the Installation's issuer key. The verified claims identify the User and the Application and limit the permitted actions.
2. **Resource access.** A Resource belongs to one `(User subject, Application)` namespace. The caller must be its owner or have a Resource Grant. The member role further limits a member's actions. The Resource stays in the owner's namespace.
3. **Node replication.** Both Nodes must be members of the Node group, and the Resource must match the Sync Rule of the receiving Node. A Resource Grant does not change what a Node holds.

Nodes do not own Resources. Removing a Node takes effect when others learn of it. For filesystems, Residency sets how a Node retains content.

## Persistence and transport libraries

The SDK and the services build on the same libraries.

### Database: `db/`

`ofdb-sql` and `ofdb-kv` provide local persistence, queries, explicit transactions, history, and CRDT reconciliation. Consumers use only these public facades:

- **Database** owns storage lifecycle, hosting, and synchronization.
- **Client** owns queries and explicit transactions.

Storage engines and implementation types stay behind this boundary. `ofdb` does not own Users, Devices, Resource authorization, peer discovery, or transport policy. Implementation invariants live in [database design](../db/design.md).

### File System: `fs/`

`offs` owns paths, file metadata, content, persistence, history, and reconciliation. Storage maps filesystems into Resource namespaces and enforces access. Residency controls local content retention. It is not Resource ownership or a Sync Rule.

### Networking: `net/`

`ofnet` provides Iroh endpoints, pairing, allowlists, mesh messages, and byte streams for Nodes. Nodes replicate over those transports. Browser direct sync uses WebRTC and the signaling server, not `ofnet`.

## Source ownership

`nathanfaucett/rs-of` is canonical. The `db/`, `fs/`, and `net/` trees in this repository are their sources of truth. Do not manually mirror changes into sibling repositories.
