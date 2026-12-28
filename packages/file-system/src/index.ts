/**
 * @ofsdk/file-system - TypeScript wrapper for the offs WASM file system
 *
 * Provides a typed, Promise-based API for offline-first file system operations
 * in the browser, using OPFS for content and IndexedDB for metadata.
 */

import type {
  ContentSelection,
  ContentSyncCursor,
  Entry,
  FileSystemHandle,
  Residency,
  ScanPage,
  FileSystemFrameTransport as SyncTransport,
} from "../pkg/file_system_wasm.js";

export type {
  Entry,
  FileMeta,
  FileSystemError,
  FileSystemErrorKind,
  FileSystemFrameTransport as SyncTransport,
  Residency,
  ScanPage,
} from "../pkg/file_system_wasm.js";

export type SyncRole = "initiator" | "responder";

let wasmModule: Promise<typeof import("../pkg/file_system_wasm.js")> | undefined;

async function loadWasm(): Promise<typeof import("../pkg/file_system_wasm.js")> {
  wasmModule ??= import("../pkg/file_system_wasm.js").then(async (module) => {
    await module.default();
    return module;
  });
  return wasmModule;
}

/**
 * In-flight opens per root. The WASM registry is a single-threaded RefCell, so
 * two concurrent opens of the same root race inside Rust ("filesystem is busy");
 * concurrent callers must share one open instead.
 */
const openPromises = new Map<string, Promise<FileSystem>>();

/** High-level file system backed by browser OPFS + IndexedDB. */
export class FileSystem {
  private handle: FileSystemHandle | undefined;
  private closed: boolean = false;
  private pending = 0;
  readonly #storageName: string;
  private constructor(handle: FileSystemHandle, root: string) {
    this.handle = handle;
    this.#storageName = root;
  }

  /** Exact persistent root passed to `open`. */
  get storageName(): string {
    return this.#storageName;
  }

  /**
   * Open a root. Concurrent calls for the same root share a single open. The
   * root is owned through an exclusive Web Lock, so a reload briefly races the
   * outgoing page. Retry a held lock for a few seconds, then reject with
   * code `root-locked`. The caller can retry after the current owner closes.
   */
  static open(root: string, { peerId }: { peerId: string }): Promise<FileSystem> {
    if (typeof peerId !== "string")
      throw Object.assign(new TypeError("peer ID is required"), {
        kind: "validation",
      });
    return FileSystem.openOnce(root, peerId);
  }

  static openLocal(root = "default"): Promise<FileSystem> {
    return FileSystem.openOnce(root);
  }

  private static openOnce(root: string, peerId?: string): Promise<FileSystem> {
    const key = JSON.stringify([root, peerId]);
    const pending = openPromises.get(key);
    if (pending) return pending;
    const promise = FileSystem.openRoot(root, peerId);
    openPromises.set(key, promise);
    return promise.finally(() => {
      openPromises.delete(key);
    });
  }

  private static async openRoot(root: string, peerId?: string): Promise<FileSystem> {
    const { FileSystemHandle } = await loadWasm();
    const maxAttempts = 20;
    for (let attempt = 1; ; attempt++) {
      try {
        const handle = await (peerId === undefined
          ? FileSystemHandle.open_local(root)
          : FileSystemHandle.open(root, peerId));
        return new FileSystem(handle, root);
      } catch (error) {
        const lockHeld = error instanceof Error && "code" in error && error.code === "root-locked";
        if (!lockHeld || attempt >= maxAttempts) throw error;
        await new Promise((resolve) => setTimeout(resolve, 150));
      }
    }
  }

  async residency(path: string): Promise<Residency> {
    return this.run((handle) => handle.residency(path));
  }

  async setResidency(path: string, residency: Residency): Promise<void> {
    await this.run((handle) => handle.set_residency(path, residency));
  }

  async entry(path: string): Promise<Entry> {
    return this.run((handle) => handle.entry(path));
  }

  async read(path: string): Promise<Uint8Array> {
    return this.run((handle) => handle.read(path));
  }

  /** Checks for the current revision without reading its bytes. */
  hasContent(path: string): Promise<boolean> {
    return this.run((handle) => handle.has_content(path));
  }

  /** Returns the byte length of the current local revision. Does not fetch missing content. */
  localContentLen(path: string): Promise<bigint> {
    return this.run((handle) => handle.local_content_len(path));
  }

  async createFile(path: string): Promise<Entry> {
    return this.run((handle) => handle.create_file(path));
  }

  async write(path: string, data: Uint8Array): Promise<Entry> {
    return this.run((handle) => handle.write(path, data));
  }

  async writeAt(
    path: string,
    expectedRevision: string,
    offset: bigint,
    data: Uint8Array
  ): Promise<number> {
    return this.run((handle) => handle.write_at(path, expectedRevision, offset, data));
  }

  /** Resizes a Full-resident file at its current revision and returns the new revision. */
  async truncate(path: string, expectedRevision: string, length: bigint): Promise<string> {
    if (BigInt.asUintN(64, length) !== length) {
      throw Object.assign(new RangeError("length must fit in an unsigned 64-bit integer"), {
        kind: "limit-exceeded",
      });
    }
    return this.run((handle) => handle.truncate(path, expectedRevision, length));
  }

  async append(path: string, data: Uint8Array): Promise<void> {
    await this.run((handle) => handle.append(path, data));
  }

  async createDir(path: string): Promise<Entry> {
    return this.run((handle) => handle.create_dir(path));
  }

  async list(path: string): Promise<Entry[]> {
    return this.run((handle) => handle.list(path));
  }

  async scan(path: string, cursor?: string, limit?: number): Promise<ScanPage> {
    return this.run((handle) => handle.scan(path, cursor, limit ?? 0));
  }

  async delete(path: string): Promise<void> {
    await this.run((handle) => handle.delete(path));
  }

  /** Permanently retire an immutable file path, even if it has not arrived. */
  async retireFile(path: string): Promise<void> {
    await this.run((handle) => handle.retireFile(path));
  }

  async rename(from: string, to: string): Promise<void> {
    await this.run((handle) => handle.rename(from, to));
  }

  async revision(path: string): Promise<string> {
    return this.run((handle) => handle.revision(path));
  }

  /**
   * Observe coalesced local metadata changes in this File System. Includes
   * incoming history applied locally. A notification carries no path or
   * revision, so read again after a wakeup, and reconcile again after a lag.
   * No events play back at subscription time. Returns a function to
   * unsubscribe.
   */
  onMetadataChange(listener: () => void): () => void {
    const handle = this.requireOpen();
    const watch = handle.watch_metadata_changes(() => listener());
    let subscribed = true;
    return () => {
      if (!subscribed) return;
      subscribed = false;
      watch.free();
    };
  }

  /** Opens a checkpoint for one content synchronization attachment. */
  openContentCursor(): Promise<ContentSyncCursor> {
    return this.run((handle) => handle.open_content_cursor());
  }

  /** Selects current file revisions since the cursor's last successful round. */
  selectContent(cursor: ContentSyncCursor, verify: boolean): Promise<ContentSelection> {
    return this.run((handle) => handle.select_content(cursor, verify));
  }

  /** Checks if a transfer candidate was superseded while its session was active. */
  contentIsCurrent(path: string, revision: string): Promise<boolean> {
    return this.run((handle) => handle.content_is_current(path, revision));
  }

  /** Exchanges metadata only. Both peers call this on the same ordered connection. */
  exchangeMetadata(
    peer: string,
    frames: SyncTransport,
    role: SyncRole,
    cursor?: ContentSyncCursor
  ): Promise<void> {
    return this.run((handle) => {
      if (role !== "initiator" && role !== "responder") {
        throw Object.assign(new Error("Invalid sync role"), {
          kind: "rejected",
        });
      }
      const initiator = role === "initiator";
      return cursor
        ? handle.exchange_selected_metadata(peer, frames, initiator, cursor)
        : handle.exchange_metadata(peer, frames, initiator);
    });
  }

  /** Pulls the current revision from a peer on a separate file-session connection. */
  fetchFile(path: string, peer: string, frames: SyncTransport): Promise<void> {
    return this.run((handle) => handle.fetch_file(path, peer, frames));
  }

  /** Pulls the current revision from this exact connection, even if the peer is not listed as a provider. */
  fetchFileFrom(path: string, peer: string, frames: SyncTransport): Promise<void> {
    return this.run((handle) => handle.fetch_file_from(path, peer, frames));
  }

  /** Serves one read-only file session for the selected path. */
  serveFile(path: string, peer: string, frames: SyncTransport): Promise<void> {
    return this.run((handle) => handle.serve_file(path, peer, frames));
  }

  /** Reject new operations and release the root after pending calls settle. */
  close(): void {
    this.closed = true;
    if (this.pending === 0) this.release();
  }

  private requireOpen(): FileSystemHandle {
    const handle = this.handle;
    if (this.closed || !handle) {
      throw Object.assign(new Error("filesystem is closed"), {
        kind: "rejected",
      });
    }
    return handle;
  }

  private async run<T>(operation: (handle: FileSystemHandle) => Promise<T>): Promise<T> {
    const handle = this.requireOpen();
    this.pending++;
    try {
      return await operation(handle);
    } finally {
      this.pending--;
      if (this.closed && this.pending === 0) this.release();
    }
  }

  private release(): void {
    const handle = this.handle;
    this.handle = undefined;
    handle?.free();
  }
}
