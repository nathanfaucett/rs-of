import type { Entry, ScanPage } from "../pkg/file_system_wasm.js";
import { failure } from "./error.js";
import type { FileOperations, FileTransactionOperations } from "./operations.js";
import type { Root } from "./root.js";
import { FileTransaction, requireUnsigned } from "./transaction.js";

/**
 * Path operations on one open File System. Every client reads and writes the same
 * committed state. Closing a client affects only that client. The operations and error
 * kinds are the same for an embedded and a remote File System.
 */
export class FileClient {
  readonly #root: Root;
  readonly #deadline: number | undefined;
  #closed: boolean = false;

  constructor(root: Root, deadline?: number) {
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

  isDirectory(path: string): Promise<boolean> {
    return this.#run((files) => files.isDirectory(path));
  }

  revision(path: string): Promise<string> {
    return this.#run((files) => files.revision(path));
  }

  /** Returns the byte length of the current local revision. Does not fetch missing content. */
  localContentLen(path: string): Promise<bigint> {
    return this.#run((files) => files.localContentLen(path));
  }

  /** Starts a transaction at the current root revision. */
  async transaction(): Promise<FileTransaction> {
    let begun: Promise<FileTransactionOperations> | undefined;
    try {
      const operations = await this.#run((files) => {
        begun = files.begin();
        return begun;
      });
      return new FileTransaction(operations, this.#root, this.#deadline);
    } catch (error) {
      // A remote File System can answer after the deadline.
      begun?.then((late) => late.close()).catch(() => {});
      throw error;
    }
  }

  /**
   * Returns a clone of this client that limits each wait for a remote File System, in
   * milliseconds. A call that exceeds it rejects with kind `timeout`, which does not prove
   * that a mutation was rolled back. An embedded File System ignores the deadline.
   */
  withDeadline(ms: bigint): FileClient {
    if (typeof ms !== "bigint" || ms <= 0n || ms > 18446744073709551615n) {
      throw failure("validation", "deadline must be a positive u64 bigint in milliseconds");
    }
    this.#check();
    return new FileClient(this.#root, Number(ms));
  }

  /** Returns an independent clone. */
  clone(): FileClient {
    this.#check();
    return new FileClient(this.#root, this.#deadline);
  }

  /** Rejects new calls of this client. Pending calls settle. */
  close(): void {
    this.#closed = true;
  }

  #check(): void {
    if (this.#closed) throw failure("rejected", "filesystem client is closed");
    this.#root.check();
  }

  async #run<T>(operation: (files: FileOperations) => Promise<T>): Promise<T> {
    this.#check();
    return this.#root.run(operation, this.#deadline);
  }
}
