import type { Entry, ScanPage } from "../pkg/file_system_wasm.js";
import { asFileSystemError, type CommitError, failure } from "./error.js";
import { Handle } from "./handle.js";
import type { FileTransactionOperations } from "./operations.js";
import type { Root } from "./root.js";

export function requireUnsigned(name: string, value: bigint): void {
  if (BigInt.asUintN(64, value) !== value) {
    throw failure("limit-exceeded", `${name} must fit in an unsigned 64-bit integer`);
  }
}

/**
 * Mutations that commit or roll back together. Reads include the staged writes, and other
 * clients do not see them before the commit. An open transaction does not block other
 * writers: if another commit changes the root, later calls reject with kind `rejected`.
 * One call runs at a time.
 */
export class FileTransaction {
  readonly #handle: Handle<FileTransactionOperations>;
  readonly #root: Root;
  readonly #deadline: number | undefined;

  constructor(operations: FileTransactionOperations, root: Root, deadline: number | undefined) {
    this.#handle = new Handle(operations, (open) => open.close(), "transaction is closed");
    this.#root = root;
    this.#deadline = deadline;
  }

  /** Reads one path entry. */
  entry(path: string): Promise<Entry> {
    return this.#run((files) => files.entry(path));
  }

  /** Checks for the current revision without reading its bytes. An absent entry gives `false`. */
  hasContent(path: string): Promise<boolean> {
    return this.#run((files) => files.hasContent(path));
  }

  read(path: string): Promise<Uint8Array> {
    return this.#run((files) => files.read(path));
  }

  createFile(path: string): Promise<Entry> {
    return this.#run((files) => files.createFile(path));
  }

  /** Replaces a file. Creates the file and its parent directories if they do not exist. */
  write(path: string, data: Uint8Array): Promise<Entry> {
    return this.#run((files) => files.write(path, data));
  }

  /** Writes at an offset if the expected revision is current. Returns the new revision. */
  async writeAt(
    path: string,
    expectedRevision: string,
    offset: bigint,
    data: Uint8Array
  ): Promise<string> {
    requireUnsigned("offset", offset);
    return this.#run((files) => files.writeAt(path, expectedRevision, offset, data));
  }

  /** Resizes a file if the expected revision is current. Returns the new revision. */
  async truncate(path: string, expectedRevision: string, length: bigint): Promise<string> {
    requireUnsigned("length", length);
    return this.#run((files) => files.truncate(path, expectedRevision, length));
  }

  append(path: string, data: Uint8Array): Promise<void> {
    return this.#run((files) => files.append(path, data));
  }

  createDir(path: string): Promise<Entry> {
    return this.#run((files) => files.createDir(path));
  }

  list(path: string): Promise<Entry[]> {
    return this.#run((files) => files.list(path));
  }

  scan(path: string, cursor?: string, limit = 0): Promise<ScanPage> {
    return this.#run((files) => files.scan(path, cursor, limit));
  }

  /** Deletes a file or an empty directory. */
  delete(path: string): Promise<void> {
    return this.#run((files) => files.delete(path));
  }

  /** Permanently retires an immutable file path, even if it has not arrived. */
  retireFile(path: string): Promise<void> {
    return this.#run((files) => files.retireFile(path));
  }

  rename(from: string, to: string): Promise<void> {
    return this.#run((files) => files.rename(from, to));
  }

  /**
   * Commits every staged mutation in one step and ends this transaction. A failed commit
   * changes nothing, except that a remote timeout has the `outcome` `unknown`.
   */
  async commit(): Promise<void> {
    let issued = false;
    try {
      await this.#run((files) => {
        issued = true;
        this.close();
        return files.commit();
      });
    } catch (error) {
      const cause = asFileSystemError(error);
      if (!issued || cause.kind !== "timeout") throw cause;
      const unknown: CommitError = Object.assign(failure("timeout", cause.message, { cause }), {
        kind: "timeout" as const,
        outcome: "unknown" as const,
      });
      throw unknown;
    }
  }

  /** Discards every staged mutation and ends this transaction. */
  async rollback(): Promise<void> {
    await this.#run((files) => {
      this.close();
      return files.rollback();
    });
  }

  /** Discards uncommitted mutations after the pending call settles. */
  close(): void {
    this.#handle.close();
  }

  async #run<T>(operation: (files: FileTransactionOperations) => Promise<T>): Promise<T> {
    this.#handle.get();
    return this.#root.run(() => this.#handle.run(operation, true), this.#deadline);
  }
}
