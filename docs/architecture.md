# Target architecture

This document defines the target composition and ownership. Current support and qualification are in [README](../README.md#current-status).

## System model

An **Installation** contains Users, Applications, OAuth Clients, Devices, permissions, and Resources. A **Node** hosts services and retained local state. A **Sync Server** is a Node that exposes synchronization APIs.

Set up one server authority for a new Installation. Add Devices to an existing Installation through Device approval. Device approval does not provision another server authority.

A Resource belongs to one `(User subject, Application)` namespace. A Device is an approved Installation endpoint. A Selection requests a Resource replica on a Device. Devices do not own Resources and may serve several Users and Applications when policy permits.

## How the parts fit

```text
apps/management
  SvelteKit UI ---- OIDC and generated HTTPS clients ----┐
  Tauri native host -- local HTTPS and sync commands ----+--> services
                                                              |
                                  IdP + Management + Device + Storage
                                                              |
                                      Storage coordinates Resource access
                                                              |
                                   +--------------------------+-------------------+
                                   |                                              |
                                   v                                              v
                         db: SQL and KV Resources                     fs: filesystem Resources
                                   |                                              |
                                   +--------------------------+-------------------+
                                                              |
                                             authorized synchronization adapters
                                                              |
                                           net transports or HTTPS/WebSocket
                                                              |
                                                         peer Nodes
```

### Application: `apps/management`

The SvelteKit frontend uses OIDC and generated IdP, Management, Device, and Storage clients for setup, sign-in, administration, Resource discovery, and Selection. The Tauri host composes the native services, serves verified local HTTPS, and exposes lifecycle, protected setup/trust-consent, reset, and maintenance controls. Native replication is driven by the Storage runtime, not by Tauri synchronization commands.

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

Each operation keeps three checks separate:

1. **Identity:** which Principal made the request? IdP OAuth/OIDC trust identifies the Principal; Device approval and endpoint key possession are separate.
2. **Resource access:** for User API access by kind and ID, Storage resolves a live Resource in the verified Application. The caller must be the owner or have a Resource Grant. The token limits the permitted actions, and the member role further limits a member's actions. The Resource stays in the owner's namespace.
3. **Replica placement:** is the Device approved, and is the Resource selected for it under the exact `(owner subject, Application, Resource kind, Resource ID, Device)` tuple? A Resource Grant does not select a Resource and is not a native replication check.

An OIDC token does not prove Device approval. Endpoint pairing does not grant Resource access. Network allowlisting is not Selection. Device revocation blocks later authorized use when learned; it does not transfer Resource ownership or erase copies already delivered.

## Networking and synchronization

A native Node may share one `ofnet` endpoint and router. `ofnet` supplies transport mechanics; services supply authenticated Installation/Device binding and protocol-specific Resource adapters. HTTPS and WebSocket paths follow the same separation.

Applications own their local data handles, data format, application validation, and User consent. Persistence facades own local data and history reconciliation. At that boundary, a sync adapter supplies authorized transport and coordinates remote exchange. Product Applications do not each implement transport or remote reconciliation.

For browser SQL, the SQL WASM facade owns reconciliation, staged validation, guarded publication, and recovery of uncertain publications. `ApplicationSdk` schedules exchanges on browser wakeups and local commits. Its Storage adapter uses a known Resource ID or resolves a creation key in the verified User/Application namespace, obtains scoped authorization, and supplies framed WebSocket connections and publication receipts. SQL does not acquire credentials or interpret Resource authorization. Native Device replication separately requires Device approval and Selection. Password Manager owns vault encryption, validation, and consent; it does not pass passwords or decrypted records to the SDK.

Local commit notifications are not durable remote replay. Earlier committed progress can survive a later failed session. Mesh forwarding does not provide transparent multihop SQL, KV, or filesystem synchronization.

## Source ownership

`nathanfaucett/rs-of` is canonical. The `db/`, `fs/`, and `net/` trees in this repository are their sources of truth. Do not manually mirror changes into sibling repositories.
