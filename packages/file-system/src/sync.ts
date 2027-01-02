import type {
  ContentSelection,
  SyncAttachmentHandle,
  FileSystemFrameTransport as SyncTransport,
} from "../pkg/file_system_wasm.js";
import { asSyncError, failure } from "./error.js";
import type { Handle } from "./handle.js";

export type SyncRole = "initiator" | "responder";

/**
 * Synchronization of one File System with one peer. It keeps the progress between
 * connections, so later sessions select only what changed. The caller owns connections,
 * authorization, and scheduling. It closes with its File System.
 *
 * Every rejection is a `SyncError`. Work that committed before a failure stays.
 */
export class SyncAttachment {
  readonly #handle: Handle<SyncAttachmentHandle>;

  constructor(handle: Handle<SyncAttachmentHandle>) {
    this.#handle = handle;
  }

  /**
   * Exchanges metadata only. Both peers call this on the same ordered connection with
   * opposite roles.
   */
  exchangeMetadata(frames: SyncTransport, role: SyncRole): Promise<void> {
    return this.#run((sync) => {
      if (role !== "initiator" && role !== "responder") {
        throw failure("rejected", "Invalid sync role");
      }
      return sync.exchangeMetadata(frames, role === "initiator");
    });
  }

  /**
   * Selects the next page of current revisions that changed since the acknowledged
   * selection. `verify` selects every current revision.
   */
  selectContent(verify: boolean): Promise<ContentSelection> {
    return this.#run((sync) => sync.selectContent(verify));
  }

  /** Reports local edits made since the last metadata exchange began. */
  localChanged(): boolean {
    return this.#handle.get().localChanged();
  }

  /** Accepts the selected content as synchronized. */
  acknowledge(): void {
    this.#handle.get().acknowledge();
  }

  /** Checks if a selected revision was superseded while its transfer was active. */
  isCurrent(path: string, revision: string): Promise<boolean> {
    return this.#run((sync) => sync.isCurrent(path, revision));
  }

  /** Checks if a path that the peer requested has content to serve. */
  hasContent(path: string): Promise<boolean> {
    return this.#run((sync) => sync.hasContent(path));
  }

  /** Fetches the current revision from the peer of a separate file connection. */
  fetchFile(path: string, frames: SyncTransport): Promise<void> {
    return this.#run((sync) => sync.fetchFile(path, frames));
  }

  /** Serves one read-only file session for the selected path. */
  serveFile(path: string, frames: SyncTransport): Promise<void> {
    return this.#run((sync) => sync.serveFile(path, frames));
  }

  /** Rejects new calls. Pending calls settle. */
  close(): void {
    this.#handle.close();
  }

  async #run<T>(operation: (sync: SyncAttachmentHandle) => Promise<T>): Promise<T> {
    try {
      return await this.#handle.run(operation);
    } catch (error) {
      throw asSyncError(error);
    }
  }
}
