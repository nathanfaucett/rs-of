# @ofsdk/file-system

Private workspace TypeScript wrapper for the browser file system. It uses OPFS
for content and IndexedDB for metadata. The WASM module is built from
`fs/file-system-wasm`. This package is not published to npm.

## Main export

`FileSystem` opens a named file system and provides file, directory, scan,
revision, residency, and lifecycle operations. The package also exports the
`Entry`, `FileMeta`, `Residency`, and `ScanPage` types from
[`src/index.ts`](src/index.ts).

## Usage

```ts
import { FileSystem } from "@ofsdk/file-system";

const fileSystem = await FileSystem.open("example");
await fileSystem.createDir("/documents");
await fileSystem.write(
  "/documents/hello.txt",
  new TextEncoder().encode("Hello, world!"),
);

const content = await fileSystem.read("/documents/hello.txt");
console.log(new TextDecoder().decode(content));
fileSystem.close();
```

## Direct Chain synchronization (optional)

Open the browser Replica with its Chain Endpoint key in lowercase hex as the
second argument to `FileSystem.open`. Use a distinct local root for each Chain,
filesystem ID, and Endpoint. The root name is local and does not go on the wire.

`exchangeFilesystem` takes a single-use runner backed by `WebRtcChainPeer.run_filesystem`
from the optional `ofdb-wasm` `chain-webrtc` build. The native peer registers the
filesystem and serves the exact ID with `NativeChainPeer::serve_webrtc_filesystem`.
Negotiate a new WebRTC attempt for metadata and another for each file fetch.
The caller supplies signaling and ICE configuration. Both peers must approve each
other; only the lower Endpoint key can offer, independent of which peer fetches.

- Metadata reconciliation preserves file IDs and revisions. It does not copy bytes.
- Fetch explicitly requests the current revision and publishes it to OPFS only
  after the file session completes. It does not change the Residency rule.
- `localContentLength` returns `null` for missing content, and `0n` for a retained
  empty file. A Full rule alone is not proof that the Replica has the content.
- The generic `FileTransport` bridge accepts only caller-authenticated peers.
  Closing the filesystem or aborting the bridge cancels work and removes its
  subscriptions. The wrapper reports cancellation or exchange failure as
  `FileSyncError`.

The WebRTC path is experimental. It serves browser pulls from a registered native
provider, with a 64 MiB limit per fetch, a 1 MiB frame limit, and bounded sessions.
It does not qualify automatic synchronization, native pulls from browser providers,
Full Residency for a whole Replica, or non-Chromium browsers.

## Build and checks

Run from the repository root:

```sh
pnpm install --frozen-lockfile
pnpm --filter @ofsdk/file-system run build
pnpm --filter @ofsdk/file-system run check
pnpm --filter @ofsdk/file-system run lint
```

`build` builds the WASM module and TypeScript output. The generated `pkg/`,
`esm/`, and `types/` directories are not tracked.

For the Chromium persistence test, run
`node packages/file-system/tests/browser-sync.mjs <playwright-module> <chromium-executable>`
after building the package. To add the real native WebRTC scenario, append the
native test executable from `cargo test -p of-chain-sdk --features native,webrtc-native --test native --no-run`
and the directory of the browser WASM build from `db/wasm` (`wasm-pack build --target web --features chain-webrtc --locked`).
The fixture exchanges SDP directly. This is not a signaling or TURN gate.

## Related

- [Rust file system crate](../../fs/file-system/README.md)
- [Package index](../README.md)
