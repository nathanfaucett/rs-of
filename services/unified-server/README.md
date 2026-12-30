# Unified development Node

The Unified Node runs the IdP, Management, Device, Storage, and signaling services for local operators.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p unified-server --features test-fixtures --test composition
```

The tests start a loopback fixture process and check requests and restart with disposable state.

## Reference

Use the [default Portless workflow](../../README.md#local-backend). Both setup choices require Unix and run on the same local HTTPS origin. The browser and Rust must trust the Portless CA. Unified setup uses the private embedded key store and does not require an OS credential-store prompt. The Node data root contains private keys and service credentials. Keep any ZIP archive of the server setup private and include the configured Replica root if it is outside the data root.

## Set up and restart

Use the protected Node code from the private file whose path the server prints. Select **Start a new Installation** or **Join an existing Installation**. You cannot change the choice for that root. The browser reuses the code from memory only. It does not persist the code. Reenter it to resume setup after a reload or an OIDC sign-in redirect. Do not share the code or put it in a URL.

- **Create:** Enter the first administrator's username and password. The Node provisions IdP, Management, Device, and Storage control state in `unified.redb`. Resource Replica data is stored separately under the Device-configured `replica_root`. The app waits for server-sent updates without polling. If the connection closes, select **Check Node status**. If Create stops, use the Node code and the original administrator details to retry. Cancel stops pending work but does not roll back changes already committed. Independent and native owner setup are unchanged.
- **Join:** Enter the existing Unified Node's HTTPS URL and a name for this Device. Check the Installation and accepting Device public key, then confirm trust before signing in as an administrator. Request pairing, then select **Approve this Device** on the same Join page. You do not need the accepting Node’s Devices page. If interrupted, enter the protected Node code and select **Resume join**. You do not need to enter the Installation URL again. If the Device API already accepted proof for the same pending Device, Resume verifies the Device ID, endpoint key, and Installation before completing Join. Approval is retained across restart. The joined Node starts native SQL replication using the retained Device key and exact Selection policy from the accepting Node. Both Devices must be approved and selected for the same Resource tuple. Join does not start a new IdP or Management authority, grant Resource access, or select Resources. It exposes only the SQL lookup and history routes needed to open an already selected owner Replica.

Keep the data root and HTTPS origins unchanged on restart. `node-admission/state` contains only the Node code and is the setup lock. Setup state is in `unified.redb`, which excludes a second live database writer. Successful Create or Join deletes `node-admission` and its code. No separate lock files remain.

There is no in-place migration from the previous split-database layout, lock-file layout, other earlier setup formats, or seeded roots. The server rejects them without modification. Preserve the old root and use `just unified --data-dir <fresh-private-path>` for a new Node.

The [Node setup contract](../../openapi/node.json) publishes IdP and Storage bases only after the Node verifies Create or verifies the selected Unified Node’s HTTPS descriptor, issuer metadata and accepting Device and records verified Device approval. Any browser origin can read the Node descriptor and events. The protected Join helper allows only the configured Management app origin and requires the Node code for writes. Pairing and approval also require an authorized User token. After Join, the descriptor points to the existing IdP and to Storage on the joined Node. The joined Node uses the authority for issuer keys, placement policy, and owner creation-key lookup. SQL history is served from the local Replica, not forwarded from the authority. A clean shutdown checkpoints local application authorization. Startup durably consumes that checkpoint before serving it. After an abrupt stop or failed checkpoint write, the joined Node needs fresh authority responses before it can serve offline access again. See [Password Manager automatic synchronization](../../apps/password-manager/README.md#signed-in-storage-synchronization) for the application workflow and limits.

Installation Devices are not Sync Server sign-in or Direct browser sync. Sync Server sign-in gives an application access to authorized remote Resources. Direct browser sync pairs browsers without joining an Installation.

## Peer signaling

The Node serves the peer signaling endpoint at `/signaling/v1/ws` on the Node origin, with no separate signaling service. An application build that names this Node suggests that origin with `/signaling` as the signaling base URL; a build without a configured Node origin suggests nothing and the person enters their own. The client appends the `/v1/ws` path itself. Set the same trusted URL on both devices. Signaling does not require Node setup or sign-in. The [signaling authentication, limits, and wire protocol](../signaling-server/README.md) are the same as for the standalone process, including optional `SIGNAL_USERNAME` and `SIGNAL_PASSWORD`. `HOST` does not apply to Unified.

## Device-local Replica storage

The Device configuration file owns the local `replica_root`. For Unified, put `replica_root: /absolute/path` in `device.yaml` under the Node data root. For desktop, use `device.yaml` under the desktop data root. Standalone Device and Storage processes must read the same Device configuration file. A configured root must already exist. Without `replica_root`, first setup creates its managed default: `replicas/` under the Unified or desktop data root, or `data/replicas/` for standalone Storage. Keep the same setting on restart.

Replicas use `databases/<user-subject>/<application-id>/<resource-id>` under that root, with `.redb` for SQL, `.kv.redb` for KV, and `.fs/` for each filesystem directory. Clients do not receive the path. Use fresh Node and Replica stores for this layout.

## Explicit seeded fixture

Run `just unified-seeded` and `pnpm --filter @ofsdk/management run dev:fixture` to use the Management Application with the seeded fixture through Portless. Password Manager test launchers provide their own fixed OAuth Client settings. The fixture's default data root is `.tmp/unified-seeded`. The direct command `cargo run --locked -p unified-server --features test-fixtures -- seeded` serves loopback HTTP. The `seeded` command is not included in default builds. Its seeded `admin@local.test` / `password` login is for tests only. Do not expose it to an untrusted network.

## Local composition qualification

Local Create, restart, and owner HTTP flows are covered by the unified-server composition tests. See [system tests](../../tests/system/README.md). The production two-Node SQL transfer check reads a selected SQL row from a joined Device’s local Replica after both processes stop. It also checks that an A-only control Resource is absent on the joined Device. The Password Manager Chromium check also opens and unlocks a selected native Replica through the joined Node. A separate Chromium case checks retained local SQL authorization after a clean shutdown and cold restart of the joined Node, and automatic native convergence after reconnect. It does not test crash recovery. Local authorization requires a valid, unexpired token and an already selected, usable Replica. It cannot authorize native peer exchange without live policy. The same local composition checks deselection, reselection, and a staged write that does not replicate after the Device learns of revocation. This does not qualify other topologies or every revocation race.
