# @ofsdk/file-system

See the [browser persistence handle conventions](../README.md#browser-persistence-handles).

Private workspace TypeScript wrapper for the browser file system. It uses OPFS
for content and IndexedDB for metadata. The WASM module is built from
`fs/file-system-wasm`. This package is not published to npm.

Browser roots start with Full Residency. A root can reopen after metadata arrives
without its content. Reads of missing content fail until sync retrieves the current
revision.

## Main export

`FileSystem` opens a named file system and provides file, directory, scan,
revision, residency, and lifecycle operations. The package also exports the
`Entry`, `FileMeta`, `Residency`, and `ScanPage` types from the generated
WASM declarations. If you omit the limit in `scan`, the File System uses its
default page size of 256 entries.

## Usage

Run the [build](#build-and-checks) from the repository root. Use a fresh browser origin with IndexedDB and OPFS.

```ts
import { FileSystem } from "@ofsdk/file-system";

const fileSystem = await FileSystem.openLocal("example");
try {
  await fileSystem.createDir("documents");
  await fileSystem.write("documents/hello.txt", new TextEncoder().encode("Hello, world!"));
  const content = await fileSystem.read("documents/hello.txt");
  console.log(new TextDecoder().decode(content)); // Hello, world!
} finally {
  fileSystem.close();
}
```

`onMetadataChange(listener)` observes coalesced local metadata changes in this
browser File System, including incoming history applied locally. The callback
carries no path or revision, so read again after a wakeup, and reconcile again
after a lag. No events replay at subscription time, and the returned function
unsubscribes. Use it to wake synchronization; do not treat it as an event
stream.

Use `retireFile` only for an immutable file path that must never be reused. It
records a [permanent marker](../../fs/behavior.md#catalog-reconciliation-and-path-deletion)
even if the file has not arrived. Use ordinary `delete` for reusable paths.

## Browser peer synchronization

The browser gives each root one exclusive owner. Close the handle when its
workspace ends. Closing rejects new calls and releases the root after admitted
calls settle. If open rejects with `code: "root-locked"`, retry after the owner
releases the root. Other stores can continue independently.

Use `FileSystem.open(root, { peerId })` with a stable, distinct Ed25519 public
key in lowercase hex. Use the same ID when the remote File System addresses
this peer. For an approved SDK connection, use its endpoint public key.
`FileSystem.openLocal(root)` does not permit synchronization. Use a separate
root for local-only data; placeholder provider IDs are not valid for sync. The app chooses the
local root, peer, and connection scopes. A `PeerConnection` satisfies
`SyncTransport`; its required `canApply` check also guards local publication. An omitted callback rejects before transport use. Supply `() => true` only for an explicit liveness-only decision.

1. Open a dedicated metadata connection. Call `exchangeMetadata(remotePeerId,
   connection, connection.role)` with an approved SDK connection. For a custom
   transport, pass `"initiator"` on one end and `"responder"` on the other. After both finish, close the connection. An entry
   can now exist even when `read(path)` fails because the bytes are not local.
2. Open a separate file-session connection with a distinct scope. On the
   provider, call `serveFile(path, remotePeerId, connection)` for the approved
   path. On the receiver, call `fetchFile(path, remotePeerId, connection)`. The
   pull requests the revision named by the receiver's metadata. After it succeeds,
   use `read(path)` to read local content.

The app owns connection lifetime. Close the connection after the pull, on failure,
or if the content is already local and the pull needs no file session. Use a new
connection for another pull. The file session permits reads of one selected path;
it does not permit remote writes. Ordered metadata uses checked KV history
with bounded batches. Reconnect compares inventories and sends only missing
history. File sessions and local metadata use the
[Content Revision digest format](../../fs/file-system/README.md#content-integrity).
A fetch with mismatched bytes fails before local publication. Metadata completion does not qualify Full Residency or
FUSE.

## Signed-in Storage synchronization

Attach one File System with `ApplicationSdk.attachFileSystem`. The File System
selects current Content Revisions after metadata exchange. Storage returns a
single-use metadata checkpoint after metadata publication. The attachment keeps
it in memory and can reuse it on the next metadata round even if a file transfer
fails. An interrupted metadata exchange discards the checkpoint. The local
content cursor advances only after the selected transfers complete. Call
`verify()` to reconcile without a checkpoint and check all current revisions.

An upload completes when Storage sends binary byte 0 after it confirms the
revision is local. A download sends byte 0 after the browser publishes the
validated revision locally. These receipts apply to one file session.

## Build and checks

Run from the repository root:

```sh
pnpm install --frozen-lockfile
pnpm --filter @ofsdk/file-system run build
pnpm --filter @ofsdk/file-system run check
pnpm --filter @ofsdk/file-system run lint
pnpm exec playwright test --config packages/file-system/browser-tests/playwright.config.mjs
```

`build` builds the WASM module and TypeScript output. The generated `pkg/`,
`esm/`, and `types/` directories are not tracked. Chromium tests cover local mutations (including truncate and local length),
offline reopen, and digest rejection and retry during sync.

## Related

- [File System operation matrix](../../fs/behavior.md#file-system-operations-by-environment)
- [Rust file system crate](../../fs/file-system/README.md)
- [Package index](../README.md)

## Error handling

Use the error `kind` field to distinguish failures such as `validation`,
`rejected`, `denied`,
`unsupported`, `limit-exceeded`, and `storage`. Do not parse messages.

## Directory conflicts

A directory and a regular file can arrive at the same path during metadata sync.
If this happens, list the directory to find the regular file at `.offs-conflict`.
You can read, edit, move, or delete the file there. The File System reserves this name.
