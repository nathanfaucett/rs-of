# Target architecture

This document defines the target composition and ownership. Current support and qualification are in [README](../README.md#current-status).

## System model

An **Installation** contains Users, Applications, OAuth Clients, Devices, permissions, and Resources. A **Node** hosts services and retained local state. A **Sync Server** is a Node that exposes synchronization APIs.

Set up one server authority for a new Installation. Add Devices to an existing Installation through Device approval. Device approval does not provision another server authority.

A Resource belongs to one `(User subject, Application)` namespace. A Device is an approved Installation endpoint. A Selection requests a Resource replica on a Device. Devices do not own Resources and may serve several Users and Applications when policy permits.

## How the parts fit

Illustrative component diagram.

```text
Management UI -- OIDC and generated HTTPS clients --> IdP, Management, Device, Storage
Tauri host ---- starts native services and provides local HTTPS

Storage runtime -- authorizes and drives native Resource replication
  |-- SQL and KV Database facades / File System facade
  +-- ofnet transport to approved peer Nodes
```

### Application: `apps/management`

The SvelteKit frontend uses the Node setup API for first-run setup. It uses OIDC for sign-in, including during Join, and generated service clients for administration, Resource discovery, and Selection. The Tauri host composes the native services, serves verified local HTTPS, and exposes lifecycle, protected setup/trust-consent, reset, and maintenance controls. The Storage runtime starts and stops native replication workers as policy and Selection change.

The application orchestrates these contracts. It does not replace service ownership or authorization. The password-manager application under `apps/password-manager` is the small encrypted-Resource reference consumer.

### Services: `services/`

- **IdP** authenticates Users and OAuth Clients and owns Applications, credentials, grants, and token-signing trust.
- **Management** owns roles, permissions, and assignments and authorizes administration.
- **Device** owns Device records, endpoint identity binding, approval, revocation, and configuration.
- **Storage** owns Resource catalogs, namespaces, Resource Grants, Resource access, Selections, and synchronization adapters.

Their HTTP contracts live in `openapi/`. `unified-server` composes the services for local development; composition does not merge their ownership.

### Database: `db/`

`ofdb-sql` and `ofdb-kv` provide local persistence, queries, explicit transactions, history, and CRDT reconciliation. Services consume only these public facades:

- **Database** owns storage lifecycle, hosting, and synchronization.
- **Client** owns queries and explicit transactions.

Storage engines and implementation types stay behind this boundary. `ofdb` does not own Users, Devices, Resource authorization, peer discovery, or transport policy. Implementation invariants live in [database design](../db/design.md).

### Filesystem: `fs/`

`offs` owns paths, file metadata, content, persistence, history, and reconciliation. Storage maps filesystems into Resource namespaces and enforces access. Full/Passthrough Residency controls local content retention; it is not Resource ownership or Selection.

### Networking: `net/`

`ofnet` provides Iroh endpoints, pairing, allowlists, mesh messages, and byte streams. Storage adapters bind authorized SQL, KV, and filesystem synchronization to those transports. Pairing and allowlisting do not grant Device approval, Resource access, or Selection.

## Context ownership

| Context    | Owns                                                                                | Does not own                                                 |
| ---------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| IdP        | Identity, credentials, Applications, OAuth Clients, grants, signing trust           | Device records, Resource catalogs, Management assignments    |
| Management | Roles, permissions, assignments, administrative authorization                       | Device or User lifecycle, Resource content                   |
| Device     | Device records, endpoint binding, approval/revocation, Device configuration         | Resources and role definitions                               |
| Storage    | Resource catalogs, namespaces, grants, access, Selections, Resource synchronization | OAuth identity, role assignments, endpoint pairing mechanics |

## Identity, Device access, and Selection

The applicable checks depend on the request:

1. **Identity:** which Principal made the request? IdP OAuth/OIDC trust identifies the Principal; Device approval and endpoint key possession are separate.
2. **Resource access:** for User API access by kind and ID, Storage resolves a live Resource in the verified Application. The caller must be the owner or have a Resource Grant. The token limits the permitted actions, and the member role further limits a member's actions. The Resource stays in the owner's namespace.
3. **Replica placement:** is the Device approved, and is the Resource selected for it under the exact `(owner subject, Application, Resource kind, Resource ID, Device)` tuple? A Resource Grant does not select a Resource and is not a native replication check.

For native replication, Storage checks Device approval and the exact Selection on both sides. For filesystems, Residency sets how the local Device retains content. Readiness reports the observed state of the Replica on the Node that serves the request. Remote Device readiness is unknown. See the [Storage API contract](../openapi/storage.json) and the [native replication lifecycle](../services/storage-server/REPLICATION.md).

Device revocation blocks later authorized use when learned; it does not transfer Resource ownership or erase copies already delivered.

## Networking and synchronization

A native Node may share one `ofnet` endpoint and router. `ofnet` supplies transport mechanics; services supply authenticated Installation/Device binding and protocol-specific Resource adapters. HTTPS and WebSocket paths follow the same separation.

Applications own their local data handles, data format, application validation, and User consent. Persistence facades own local data and history reconciliation. At that boundary, a sync adapter supplies authorized transport and coordinates remote exchange. Product Applications do not each implement transport or remote reconciliation.

The architecture supports these synchronization paths.

| Path                      | Authorization and transport                                                                                                                   |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| Signed-in browser sync    | The User signs in with OIDC. The SDK obtains scoped Storage access. Password Manager attaches a vault after the User links it to the account. |
| Direct browser sync       | The application supplies a sync scope and mutual peer approval. Signaling introduces the peers, then the SDK opens a WebRTC transport.        |
| Native Device replication | The Storage runtime admits approved Installation Devices with exact Selections and exchanges Resource history over native transports.         |

For signed-in browser SQL, the SQL WASM facade owns reconciliation, staged validation, guarded publication, and recovery of uncertain publications. `ApplicationSdk` schedules exchanges on browser wakeups and local commits. Its Storage adapter uses a known Resource ID or resolves a creation key in the verified User/Application namespace, obtains scoped authorization, and supplies framed WebSocket connections and publication receipts. SQL does not acquire credentials or interpret Resource authorization. Password Manager owns vault encryption, validation, and consent; it does not pass passwords or decrypted records to the SDK.

See [persistence synchronization levels](persistence-sync.md) and [direct peer transport](../packages/sdk/direct-peer-transport.md) for the application interfaces.

Local commit notifications are not durable remote replay. Earlier committed progress can survive a later failed session. Mesh forwarding does not provide transparent multihop SQL, KV, or filesystem synchronization.

## Source ownership

`nathanfaucett/rs-of` is canonical. The `db/`, `fs/`, and `net/` trees in this repository are their sources of truth. Do not manually mirror changes into sibling repositories.
