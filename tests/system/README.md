# System tests

Run from the repository root on Linux. These tests launch real binaries and use isolated temporary state. A listed test is not a passing qualification result.

## Available checks

Run the non-ignored private-root regression:

```sh
cargo test -p idp-unified --test system_create create::root_is_private -- --exact --nocapture
```

Run the local unified-server composition tests:

```sh
cargo test --locked -p unified-server --features test-fixtures --test composition
```

The composition source starts the actual binary with fresh state. It covers local health/discovery, sign-in and PKCE flows, seeded Users, Resource use, restart, and HTTP/TLS variants. A passing run qualifies only that local composition path, not independent deployment or the target shared-Device model.

Run the services against a separate Node process. The test moves a stopped deployment to a Node and starts the IdP, Management and Storage without local data. It covers policy changes, SQL and File System sync, Resource Grants, a new signing secret, service restart and a second Node with the same data:

```sh
cargo test --locked -p idp-unified --test services_on_a_node
```

## Production Unified Join

Requires the Node.js version in `.nvmrc` and OpenSSL. The test uses two fresh roots, production Unified processes, and a local HTTPS proxy with a test certificate. It checks public Create, protected Join, trust confirmation, pending resume, Device approval, and a receiving Node restart with the authority stopped.

```sh
cargo build --locked -p unified-server --bin unified-server
node tests/system/unified-join.mjs target/debug/unified-server
```

This does not test the browser UI or native Replica placement.

### Production native SQL transfer

Run on Linux with the same prerequisites:

```sh
cargo build --locked -p unified-server --bin unified-server --example check-native-transfer --example sign-join-test-approval
node tests/system/unified-join.mjs target/debug/unified-server --transfer
```

The test approves B while it is stopped and resumes Join for the same Device. It selects SQL and KV Resources for both Nodes and a control Resource for A only. It edits both Replicas while the Nodes are disconnected, then verifies the data after restart. It also checks readiness on both Nodes, verifies that SQL and KV values larger than one sync frame and a reset KV generation converge, and verifies that B applies deselection while A's address discovery returns 502. Ubuntu CI runs the same command.

## Ignored independent-process scenarios

`tests/system_create.rs` contains five serial, ignored scenarios:

- independent Create and Resource use;
- retained restart;
- permission and Resource denial;
- SQL access for a second User with a Resource Grant; and
- paired Device approval followed by the currently unavailable independent Storage Selection path.

The test-only `examples/system-test-service.rs` launcher dispatches `OF_SYSTEM_SERVICE` to the existing IdP, Device, Storage, or Management CLI entry point. It does not implement service logic.

Build the launcher, then run the scenarios:

```sh
cargo build -j 8 -p idp-unified --example system-test-service
cargo test -j 8 -p idp-unified --test system_create -- --ignored --test-threads=1 --nocapture
```

Use the same Cargo target directory and profile for both commands. These scenarios launch real service processes with isolated temporary state. Run them serially. The non-ignored private-root regression is separate.

## What the process scenarios cover

The source drives generated clients against independent IdP, Device, Storage, and Management entry points. It checks current Create retries, restart, retained endpoint evidence, token/grant denial, and namespace authorization. The Selection-boundary probe verifies Management enrollment permission, approves a paired Device through Device, and creates a SQL Resource through Storage; the independent Storage Selection request then returns the observed `503 Service Unavailable`. The independent Storage builder attaches IdP introspection but no Management policy/application ID or Device client, and starts HTTP-only Storage. The paired key is not a running second Node, so this is not native replication acceptance.

Filesystem cases exercise exact file bytes, deletion/listing behavior, local Residency transitions, Resource deletion, and retained restart. Authorization cases cover actor/Application substitution, wrong audience, restricted-User permission decisions, ungranted Device actions, read-only writes, and wrong Resource kinds. The process test also observes that deleting a User does not revoke an already-issued, unexpired access token; the existing Filesystem WebSocket and Storage catalog remain usable with that token.

The shared SQL scenario uses two real Users in one Application. The owner grants read-write access, the member reads and writes through the generated Storage client, and the owner sees the committed row. A read-only grant denies writes and permits only Pull on the SQL WebSocket. After revocation, the next attach with the same token is denied. The fixture enables the sync audience through the public IdP API. This qualifies local process composition only, not browser, WAN, or shared-Device convergence.

These tests cover independent setup and Resource use within one Application. The Selection-boundary probe does not qualify shared Installation Devices across Users and Applications, two-Device offline convergence, learned Device revocation, exact deselection, or Resource ownership after revocation. See [target architecture](../../docs/architecture.md).

## Safety and qualification boundaries

Fixtures use private temporary roots, mock credential providers, and mock OS-trust commands. They do not use a real secure store or install OS trust. Child processes are killed and reaped before normal cleanup. Failure diagnostics can retain private local files; do not publish them.

The scenarios use bounded startup/request/protocol waits and reduced test password cost. They do not qualify production password settings, WAN behavior, default stack sizes, real OS trust, remote filesystem content fetching, or every crash/recovery point.

One-process local composition is not evidence of multi-Node replication. Device revocation tests are not evidence of Resource ownership transfer or remote erasure; neither is a target guarantee. Database-file layout in one test is not a requirement for every deployment.

GitHub Actions records current and historical results.
