/**
 * @ofsdk/file-system - TypeScript wrapper for the offs WASM file system
 *
 * Provides a typed, Promise-based API for offline-first file system operations
 * in the browser, using OPFS for content and IndexedDB for metadata.
 */

import type { FileSystemFrameTransport } from "../pkg/file_system_wasm.js";

export type { FileSystemFrameTransport };

interface WasmModule {
  default(): Promise<void>;
  FileSystemHandle: {
    open(root: string, nodeId: string): Promise<WasmFileSystemHandle>;
    open_local(root: string): Promise<WasmFileSystemHandle>;
  };
}

export type Residency = "full" | "passthrough";

export interface FileMeta {
  file_id: string;
  revision: string;
  kind: "File" | "Directory";
  mode: number;
}

export interface Entry {
  path: string;
  meta: FileMeta;
}

export interface ScanPage {
  entries: Entry[];
  next?: string;
}

interface WasmFileSystemHandle {
  residency(path: string): Promise<Residency>;
  set_residency(path: string, residency: Residency): Promise<void>;
  entry(path: string): Promise<Entry>;
  read(path: string): Promise<Uint8Array>;
  has_content(path: string): Promise<boolean>;
  local_content_len(path: string): Promise<bigint>;
  create_file(path: string): Promise<Entry>;
  write(path: string, data: Uint8Array): Promise<Entry>;
  write_at(
    path: string,
    expectedRevision: string,
    offset: bigint,
    data: Uint8Array
  ): Promise<number>;
  truncate(path: string, expectedRevision: string, length: bigint): Promise<string>;
  append(path: string, data: Uint8Array): Promise<void>;
  create_dir(path: string): Promise<Entry>;
  list(path: string): Promise<Entry[]>;
  scan(path: string, cursor?: string, limit?: number): Promise<ScanPage>;
  delete(path: string): Promise<void>;
  rename(from: string, to: string): Promise<void>;
  revision(path: string): Promise<string>;
  exchange_metadata(
    peer: string,
    frames: FileSystemFrameTransport,
    initiator: boolean
  ): Promise<void>;
  fetch_file(path: string, peer: string, frames: FileSystemFrameTransport): Promise<void>;
  fetch_file_from(path: string, peer: string, frames: FileSystemFrameTransport): Promise<void>;
  serve_file(path: string, peer: string, frames: FileSystemFrameTransport): Promise<void>;
  close(): void;
}

let wasmModule: Promise<WasmModule> | undefined;

async function loadWasm(): Promise<WasmModule> {
  wasmModule ??= import("../pkg/file_system_wasm.js").then(async (module) => {
    await module.default();
    return module as unknown as WasmModule;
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
  private readonly handle: WasmFileSystemHandle;
  readonly #storageName: string;
  private constructor(handle: WasmFileSystemHandle, root: string) {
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
   * outgoing page; retry that case for a few seconds before failing. Any other
   * error, or a genuinely held lock, fails immediately.
   */
  static open(root: string, { peerId }: { peerId: string }): Promise<FileSystem> {
    if (typeof peerId !== "string") throw new TypeError("peer ID is required");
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
        await handle.set_residency("", "full");
        return new FileSystem(handle, root);
      } catch (error) {
        const lockHeld =
          error instanceof Error && error.message.includes("owned by another context");
        if (!lockHeld || attempt >= maxAttempts) throw error;
        await new Promise((resolve) => setTimeout(resolve, 150));
      }
    }
  }

  async residency(path: string): Promise<Residency> {
    return this.handle.residency(path);
  }

  async setResidency(path: string, residency: Residency): Promise<void> {
    await this.handle.set_residency(path, residency);
  }

  async entry(path: string): Promise<Entry> {
    return this.handle.entry(path);
  }

  async read(path: string): Promise<Uint8Array> {
    return this.handle.read(path);
  }

  /** Checks for the current revision without reading its bytes. */
  hasContent(path: string): Promise<boolean> {
    return this.handle.has_content(path);
  }

  /** Returns the byte length of the current local revision. Does not fetch missing content. */
  localContentLen(path: string): Promise<bigint> {
    return this.handle.local_content_len(path);
  }

  async createFile(path: string): Promise<Entry> {
    return this.handle.create_file(path);
  }

  async write(path: string, data: Uint8Array): Promise<Entry> {
    return this.handle.write(path, data);
  }

  async writeAt(
    path: string,
    expectedRevision: string,
    offset: bigint,
    data: Uint8Array
  ): Promise<number> {
    return this.handle.write_at(path, expectedRevision, offset, data);
  }

  /** Resizes a Full-resident file at its current revision and returns the new revision. */
  async truncate(path: string, expectedRevision: string, length: bigint): Promise<string> {
    if (BigInt.asUintN(64, length) !== length) {
      throw new RangeError("length must fit in an unsigned 64-bit integer");
    }
    return this.handle.truncate(path, expectedRevision, length);
  }

  async append(path: string, data: Uint8Array): Promise<void> {
    await this.handle.append(path, data);
  }

  async createDir(path: string): Promise<Entry> {
    return this.handle.create_dir(path);
  }

  async list(path: string): Promise<Entry[]> {
    return this.handle.list(path);
  }

  async scan(path: string, cursor?: string, limit?: number): Promise<ScanPage> {
    return this.handle.scan(path, cursor, limit);
  }

  async delete(path: string): Promise<void> {
    await this.handle.delete(path);
  }

  async rename(from: string, to: string): Promise<void> {
    await this.handle.rename(from, to);
  }

  async revision(path: string): Promise<string> {
    return this.handle.revision(path);
  }

  /** Exchanges metadata only. Both peers call this on the same ordered connection. */
  exchangeMetadata(
    peer: string,
    frames: FileSystemFrameTransport,
    role: "initiator" | "responder"
  ): Promise<void> {
    return this.handle.exchange_metadata(peer, frames, role === "initiator");
  }

  /** Pulls the current revision from a peer on a separate file-session connection. */
  fetchFile(path: string, peer: string, frames: FileSystemFrameTransport): Promise<void> {
    return this.handle.fetch_file(path, peer, frames);
  }

  /** Pulls the current revision from this exact connection, even if the peer is not listed as a provider. */
  fetchFileFrom(path: string, peer: string, frames: FileSystemFrameTransport): Promise<void> {
    return this.handle.fetch_file_from(path, peer, frames);
  }

  /** Serves one read-only file session for the selected path. */
  serveFile(path: string, peer: string, frames: FileSystemFrameTransport): Promise<void> {
    return this.handle.serve_file(path, peer, frames);
  }

  close(): void {
    this.handle.close();
  }
}
