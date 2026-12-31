# Glossary map

## Shared model

- [Shared vocabulary](GLOSSARY.md): Direct Sync, Device Group, Sync Rule, Room, Installation, Node, Sync Server, User, Application, Device, Resource, Replica, and Selection.
- [Product goal](docs/goal.md): north-star workflow, milestones, and non-goals.
- [Target architecture](docs/architecture.md): ownership and trust boundaries.
- [Current support](README.md#current-status): implemented and qualified behavior.

## Contexts

| Context    | Vocabulary                                             | Design and contracts                                                                                                                                                                                              |
| ---------- | ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| IdP        | [Identity Provider](services/idp-service/GLOSSARY.md)  | [Design](services/idp-service/docs/design.md), [local security](services/idp-service/docs/local-security.md)                                                                                                      |
| Management | [Management](services/management-service/GLOSSARY.md)  | [Policy persistence](services/management-service/README.md), [target ownership](docs/architecture.md#context-ownership)                                                                                           |
| Device     | [Device](services/device-service/GLOSSARY.md)          | [Target ownership](docs/architecture.md#context-ownership)                                                                                                                                                        |
| Storage    | [Storage](services/storage-service/GLOSSARY.md)        | [Design](services/storage-service/docs/design.md), [API](services/storage-service/docs/api.md), [security](services/storage-service/docs/security.md), [sync](services/storage-service/docs/sync-architecture.md) |
| `ofdb`     | [Database terms](GLOSSARY.md#database-ofdb)            | [Overview](db/README.md), [design](db/design.md)                                                                                                                                                                  |
| `ofnet`    | [Endpoint Mesh terms](GLOSSARY.md#endpoint-mesh-ofnet) | [Overview](net/README.md), [crate](net/iroh-chain/README.md)                                                                                                                                                      |
| `offs`     | [File System terms](GLOSSARY.md#file-system-offs)      | [Overview](fs/README.md), [crate](fs/file-system/README.md)                                                                                                                                                       |

Each context covers its related model, service, server, and client packages. Definitions belong in the relevant glossary. Current contracts belong in stable topic files. Commit-specific evidence belongs in CI records, not in definitions or tracked task notes.

Password Manager defines [vault sharing terms](apps/password-manager/GLOSSARY.md).

## Relationships

- The SDK owns application Device Groups. The Device service administers the Node Group and Sync Rules through the Node that the services use. Sync Rules do not filter Resources yet; the Selection entries here describe current contracts.
- IdP owns identity and OAuth trust. It does not own Devices or Resources.
- Management owns authorization policy. Device owns membership of the Node Group.
- Membership permits a Node to sync with the Installation. Selection states which Resource should have a replica on that Device.
- Storage owns Resource catalogs, Resource Grants, and access. A shared Resource stays in its owner's User/Application namespace.
- `ofdb` and `offs` own persistence and reconciliation. `ofnet` owns generic transport mechanics. `of` owns domain authorization and protocol adapters.
- Pairing is not general access. Allowlisting is not Resource authorization. Mesh messages are not transparent Resource synchronization.
