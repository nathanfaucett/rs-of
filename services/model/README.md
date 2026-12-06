# Shared models

`of-model` contains shared domain types and wire contracts. It has no default features and uses `core` and `alloc` where enabled dependencies permit.

## Current modules

| Module                | Contents                                                                          |
| --------------------- | --------------------------------------------------------------------------------- |
| `config`              | `Environment` and `ServerConfig`                                                  |
| `contract`            | Common token, health, authorization, and replication payloads                     |
| `device`              | Device, enrollment, pairing, approval, restriction, and selection types           |
| `idp`                 | Identity entities and OAuth/OIDC contracts                                        |
| `storage`             | Resource identities, namespaces, catalogs, sessions, and synchronization payloads |
| `server`              | HTTP contracts shared by router handlers                                          |
| `http`                | Generated Rust wire models and re-exports used by generated clients               |
| `setup`, `oauth_user` | Setup and User payload contracts                                                  |

The crate also contains `id`, error, JSON, and parsing helpers.

## Features

- `std`: standard-library support.
- `ofdb`: SQL row-mapping support through the public `ofdb-sql` API; enables `std`.
- `utoipa`: OpenAPI schema support; enables `std`.
- `axum`: Axum identity error responses.
- `wasm`: Wasm serialization bindings.

OpenAPI files under `openapi/` are the HTTP contract source. Generated `http` modules are consumers of that contract, not a second hand-written API specification.

Service contexts own their current SQL schemas. Services use `ofdb-sql` and `ofdb-kv` facades for lifecycle, synchronization, queries, and transactions. They do not depend directly on internal engine, redb, or B-tree crates.
