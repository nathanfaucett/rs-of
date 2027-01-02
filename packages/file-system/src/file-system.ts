import type { Residency } from "../pkg/file_system_wasm.js";
import { FileClient } from "./client.js";
import { asSyncError } from "./error.js";
import { Handle } from "./handle.js";
import type { FileOperations } from "./operations.js";
import { Root } from "./root.js";
import { SyncAttachment } from "./sync.js";
import { loadWasm } from "./wasm.js";

/**
 * In-flight opens per root. The WASM registry is a single-threaded RefCell, so
 * two concurrent opens of the same root race inside Rust ("filesystem is busy");
 * concurrent callers must share one open instead.
 */
const openPromises = new Map<string, Promise<FileSystem>>();

/**
 * An open File System. It owns the lifecycle, Residency, change observation, and
 * synchronization. `client()` creates handles for path operations.
 */
export class FileSystem {
  readonly #root: Root;
  readonly #attachments = new Set<SyncAttachment>();
  readonly #storageName: string | undefined;

  private constructor(root: Root, storageName?: string) {
    this.#root = root;
    this.#storageName = storageName;
  }

  /** Exact persistent root passed to `open`. Absent for in-memory and remote File Systems. */
  get storageName(): string | undefined {
    return this.#storageName;
  }

  /**
   * Opens a root. Concurrent calls for the same root share a single open. The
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

  /** Opens a root that cannot synchronize. */
  static openLocal(root = "default"): Promise<FileSystem> {
    return FileSystem.openOnce(root);
  }

  /** Opens an empty File System that ends when it closes. It cannot synchronize. */
  static async inMemory(): Promise<FileSystem> {
    const { FileSystemHandle } = await loadWasm();
    const handle = FileSystemHandle.inMemory();
    return new FileSystem(new Root(handle.client(), handle));
  }

  /**
   * Uses a remote File System through a caller-supplied adapter. The adapter owns the
   * connection, credentials, and protocol. Residency and synchronization belong to the
   * remote owner and reject with kind `unsupported`.
   */
  static connect(operations: FileOperations): FileSystem {
    return new FileSystem(new Root(operations));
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
          ? FileSystemHandle.openLocal(root)
          : FileSystemHandle.open(root, peerId));
        return new FileSystem(new Root(handle.client(), handle), root);
      } catch (error) {
        const lockHeld = error instanceof Error && "code" in error && error.code === "root-locked";
        if (!lockHeld || attempt >= maxAttempts) throw error;
        await new Promise((resolve) => setTimeout(resolve, 150));
      }
    }
  }

  /** Creates an independent handle for path operations. */
  client(): FileClient {
    this.#root.check();
    return new FileClient(this.#root);
  }

  async residency(path: string): Promise<Residency> {
    return this.#root.run(() => this.#root.control().residency(path));
  }

  async setResidency(path: string, residency: Residency): Promise<void> {
    await this.#root.run(() => this.#root.control().setResidency(path, residency));
  }

  /**
   * Observes coalesced local metadata changes in this File System. Includes
   * incoming history applied locally. A notification carries no path or
   * revision, so read again after a wakeup, and reconcile again after a lag.
   * No events play back at subscription time. Returns a function to
   * unsubscribe.
   */
  onMetadataChange(listener: () => void): () => void {
    const watch = this.#root.control().watchMetadataChanges(() => listener());
    let subscribed = true;
    return () => {
      if (!subscribed) return;
      subscribed = false;
      watch.free();
    };
  }

  /** Starts synchronization with one peer. Each attachment has its own progress. */
  async attach(peer: string): Promise<SyncAttachment> {
    try {
      const wasm = await this.#root.run(() => this.#root.control().attach(peer));
      const attachment = new SyncAttachment(
        new Handle(
          wasm,
          (handle) => {
            this.#attachments.delete(attachment);
            handle.free();
          },
          "synchronization attachment is closed"
        )
      );
      try {
        this.#root.check();
      } catch (error) {
        attachment.close();
        throw error;
      }
      this.#attachments.add(attachment);
      return attachment;
    } catch (error) {
      throw asSyncError(error);
    }
  }

  /**
   * Rejects new calls of this File System and everything derived from it. The root is
   * released after pending calls settle.
   */
  close(): void {
    for (const attachment of this.#attachments) attachment.close();
    this.#root.close();
  }
}
