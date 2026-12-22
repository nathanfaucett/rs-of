# Unified development Node

Use the [default Portless workflow](../../README.md#local-backend). Both setup choices require Unix and run on the same local HTTPS origin. The browser and Rust must trust the Portless CA. Unified setup uses the private embedded key store and does not require an OS credential-store prompt. Protect the data root and its backups: the database contains private keys and service credentials.

## Set up and restart

Use the protected Node code from the private file whose path the server prints. Select **Start a new Installation** or **Join an existing Installation**. You cannot change the choice for that root. The browser reuses the code from memory only. It does not persist the code. Reenter it to resume setup after a reload or an OIDC sign-in redirect. Do not share the code or put it in a URL.

- **Create:** Enter the first administrator's username and password. The Node provisions IdP, Management, Device, and Storage control state in `unified.redb`. Resource Replica data is stored separately under the Device-configured `replica_root`. The app waits for server-sent updates without polling. If the connection closes, select **Check Node status**. If Create stops, use the Node code and the original administrator details to retry. Cancel stops pending work but does not roll back changes already committed. Independent and native owner setup are unchanged.
- **Join:** Supply the existing Installation's HTTPS bases, an OAuth Client registered for this app's `/setup/join` redirect, and the accepting Device public key. Sign in to the existing Installation with permission to enroll Devices. Request pairing, then approve this Device in the existing Installation. The Node code does not replace remote approval, grant Resource access, or select Resources. If interrupted, use **Resume join** with the Node code, then retry the exact pairing with the same User. The Device owner must support exact pairing retries. Join uses the shared database for its local state and does not start local owner services.

Keep the data root and HTTPS origins unchanged on restart. `node-admission/state` contains only the Node code and is the setup lock. Setup state is in `unified.redb`, which excludes a second live database writer. Successful Create or Join deletes `node-admission` and its code. No separate lock files remain.

There is no in-place migration from the previous split-database layout, lock-file layout, other earlier setup formats, or seeded roots. The server rejects them without modification. Preserve the old root and use `just unified --data-dir <fresh-private-path>` for a new Node.

The [Node setup contract](../../openapi/node.json) publishes IdP and Storage bases only after the Node verifies Create or verifies the selected Installation’s owner evidence and records verified Device approval. The Node answers every browser origin with every method and header. Any host, including a public site such as GitHub Pages, can read the descriptor, read the events, and post the setup calls. The protected Node code and the OAuth tokens decide access, not the requesting origin. After Join, Password Manager uses the published IdP and Storage bases of the existing Installation independently. See [Password Manager automatic synchronization](../../apps/password-manager/README.md#automatic-synchronization) for the application workflow and limits.

## Peer signaling

The Node serves the peer signaling endpoint at `/signaling/v1/ws` on the Node origin, with no separate signaling service. An application build that names this Node suggests that origin with `/signaling` as the signaling base URL; a build without a configured Node origin suggests nothing and the person enters their own. The client appends the `/v1/ws` path itself. Set the same trusted URL on both devices. Signaling does not require Node setup or sign-in. The [signaling authentication, limits, and wire protocol](../signaling-server/README.md) are the same as for the standalone process, including optional `SIGNAL_USERNAME` and `SIGNAL_PASSWORD`. `SIGNAL_BIND` does not apply to Unified.

## Device-local Replica storage

The Device configuration file owns the local `replica_root`. For Unified, put `replica_root: /absolute/path` in `device.yaml` under the Node data root. For desktop, use `device.yaml` under the desktop data root. Standalone Device and Storage processes must read the same Device configuration file. A configured root must already exist. Without `replica_root`, first setup creates its managed default: `replicas/` under the Unified or desktop data root, or `data/replicas/` for standalone Storage. Keep the same setting on restart.

Replicas use `databases/<user-subject>/<application-id>/<resource-id>` under that root, with `.redb` for SQL, `.kv.redb` for KV, and `.fs/` for each filesystem directory. Clients do not receive the path. Use fresh Node and Replica stores for this layout.

## Explicit seeded fixture

Run `just unified-seeded` and `pnpm --filter @ofsdk/management run dev:fixture` to use the Management Application with the seeded fixture through Portless. Password Manager test launchers provide their own fixed OAuth Client settings. The fixture's default data root is `.tmp/unified-seeded`. The direct command `cargo run --locked -p unified-server --features test-fixtures -- seeded` serves loopback HTTP. The `seeded` command is not included in default builds. Its seeded `admin@local.test` / `password` login is for tests only. Do not expose it to an untrusted network.

## Local composition qualification

Local Create, restart, and owner HTTP flows are covered by the unified-server composition tests. See [system tests](../../tests/system/README.md). Broader Portless browser qualification is incomplete.
