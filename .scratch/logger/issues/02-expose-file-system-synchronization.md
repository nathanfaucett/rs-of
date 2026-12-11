# 02: Expose public offline-first File System synchronization

**What to build:** An application can open the existing offline-first browser File System, attach it through the public SDK/Storage adapter seam, and synchronize file metadata and content through the verified User/Application namespace. This supplies the platform capability Logger needs for images without implementing Logger-specific transport or reconciliation.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

## Scope and non-goals

- Extend the existing public File System wrapper, SDK, or Storage adapter where needed to expose the offline-first synchronization behavior already owned by the platform.
- Keep local OPFS and IndexedDB operation independent of identity and network availability.
- Use the existing Storage ownership, authorization, connection, revision, and cleanup contracts.
- Do not build Logger UI, use the server-authoritative Storage collection as an offline store, add Device Selection, or create another synchronization protocol.

## Acceptance checks

- [x] A caller can open a persistent local File System and attach that exact handle through a public SDK or Storage adapter interface without duplicating Resource identity configuration.
- [x] Local file create, write, read, rename, and delete work without sign-in and survive reopen from OPFS and IndexedDB.
- [x] Real-backend acceptance covers initial file/content upload and clean-profile restore through the verified User/Application namespace.
- [x] Independent offline edits on two browser profiles converge after reconnection without losing file content or metadata.
- [x] Detach, sign-out, cancellation, failed connection, and obsolete identity handling clean up according to the existing SDK ownership contracts and never delete local content.
- [x] Synchronization status and failures are visible through the public interface; a successful attach alone is not accepted as evidence of synchronization.
- [ ] Focused File System, SDK/Storage adapter, real composition, check, lint, and browser tests pass, including affected dependents.
- [x] Public documentation states the supported browser workflow and remaining replication limits.

## Evidence and qualification limits

The Chromium clean-restore test reads the same photo bytes after the source closes. The Storage scale gate also confirms merged files by SHA-256. These tests use the offline-first SDK adapter, not the remote file operations socket.

## Comments

- Work status: in progress. Plan updated after rebasing onto origin/main: main now owns the generic FS sync seam, so no new Storage WS protocol is needed.
- Already public on main: `FileSystem.open(root, { peerId })` + `exchangeMetadata`/`fetchFile`/`serveFile` over a `FileSystemFrameTransport` (`packages/file-system`); the SDK `PeerConnection` satisfies that transport (`packages/sdk/src/peer-transport.ts`). FS metadata syncs with the KV snapshot protocol on the same generic transport; file content moves through read-only file sessions on a separate scoped connection. Browser-covered by `tests/direct-peer-owners/owners.pw.mjs` (metadata-before-content, fetch/serve, permission denial).
- Remaining: a public SDK attach adapter (`packages/sdk/src/fs-sync.ts`) that attaches an open FileSystem handle to an approved peer connection with status reporting, wake-on-online/focus, and detach-without-delete, plus README/doc lines. Server side stays as main left it (iroh P2P; Storage validation for direct peer is waived per `.scratch/direct-peer-sdk/spec.md`).

- Current work status: in progress.
- The signed-in `ApplicationSdk.attachFileSystem` binds the exact open local root to a verified Storage namespace. The real-Node Chromium tests cover restore with the source closed, offline additions, and sign-out retention. SDK tests cover detach, failed sessions, and replacement. The package-owned Chromium test covers offline create, write, rename, delete, and reopen without sign-in. The final dependent check remains open.
