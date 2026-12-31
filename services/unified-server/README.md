# Unified development Node

The Unified Node runs the IdP, Management, Device, Storage, and signaling services for local operators.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p unified-server --features test-fixtures --test composition
```

The tests start a loopback fixture process and check requests and restart with disposable state.

## Reference

Use the [default Portless workflow](../../README.md#local-backend). Setup requires Unix and runs on the local HTTPS origin. The browser and Rust must trust the Portless CA. Unified setup encrypts issuer keys in KV. Back up the owner-only `idp-signing.secret` separately from `unified.redb`. See [signing key operations](../idp-service/docs/design.md#identity-and-issuer-keys). The Node data root contains private keys and service credentials. Keep any ZIP archive of the server setup private and include the configured Replica root if it is outside the data root.

## Set up and restart

Use the protected Node code from the private file whose path the server prints. The browser reuses the code from memory only. It does not persist the code. Reenter it to resume setup after a reload or an OIDC sign-in redirect. Do not share the code or put it in a URL.

Enter the first administrator's username and password. The Node provisions IdP, Management, Device, and Storage control state in `unified.redb`. Resource Replica data is stored separately under the Device-configured `replica_root`. The app waits for server-sent updates without polling. If the connection closes, select **Check Node status**. If Create stops, use the Node code and the original administrator details to retry. Cancel stops pending work but does not roll back changes already committed. Independent and native owner setup are unchanged.

The server is the first Node of the Installation. To add another Node, open **Devices** in Management and follow [Add a Node](../data-node/README.md#add-a-node). A second server cannot join an existing Installation.

Keep the data root and HTTPS origins unchanged on restart. `node-admission/state` contains only the Node code and is the setup lock. Setup state is in `unified.redb`, which excludes a second live database writer. Successful Create deletes `node-admission` and its code. No separate lock files remain.

There is no in-place migration from the previous split-database layout, lock-file layout, other earlier setup formats, or seeded roots. The server rejects them without modification. Preserve the old root and use `just unified --data-dir <fresh-private-path>` for a new Node.

The [Node setup contract](../../openapi/node.json) publishes IdP and Storage bases only after the Node verifies Create. Any browser origin can read the Node descriptor and events.

Installation Devices are not Sync Server sign-in or Direct browser sync. Sync Server sign-in gives an application access to authorized remote Resources. Direct browser sync pairs browsers without an Installation.

## Peer signaling

The Node serves the peer signaling endpoint at `/signaling/v1/ws` on the Node origin, with no separate signaling service. An application with this Node as its Sync Server uses that origin with `/signaling` as its default signaling server. Without a Node, an application uses its own default. The client appends the `/v1/ws` path itself. An invitation carries the server to the other device. Signaling does not require Node setup or sign-in. The [signaling authentication, limits, and wire protocol](../signaling-server/README.md) are the same as for the standalone process, including optional `SIGNAL_USERNAME` and `SIGNAL_PASSWORD`. `HOST` does not apply to Unified.

## Device-local Replica storage

The Device configuration file owns the local `replica_root`. For Unified, put `replica_root: /absolute/path` in `device.yaml` under the Node data root. For desktop, use `device.yaml` under the desktop data root. Standalone Device and Storage processes must read the same Device configuration file. A configured root must already exist. Without `replica_root`, first setup creates its managed default: `replicas/` under the Unified or desktop data root, or `data/replicas/` for standalone Storage. Keep the same setting on restart.

Replicas use `databases/<user-subject>/<application-id>/<resource-id>` under that root, with `.redb` for SQL, `.kv.redb` for KV, and `.fs/` for each filesystem directory. Clients do not receive the path. Use fresh Node and Replica stores for this layout.

## Explicit seeded fixture

Run `just unified-seeded` and `pnpm --filter @ofsdk/management run dev:fixture` to use the Management Application with the seeded fixture through Portless. Password Manager test launchers provide their own fixed OAuth Client settings. The fixture's default data root is `.tmp/unified-seeded`. The direct command `cargo run --locked -p unified-server --features test-fixtures -- seeded` serves loopback HTTP. The `seeded` command is not included in default builds. Its seeded `admin@local.test` / `password` login is for tests only. Do not expose it to an untrusted network.

## Local composition qualification

Local Create, restart, and owner HTTP flows are covered by the unified-server composition tests. See [system tests](../../tests/system/README.md). [Data Node process tests](../data-node/README.md) cover sync between Nodes, invitations and removal.
