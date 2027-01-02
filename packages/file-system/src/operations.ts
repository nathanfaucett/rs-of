import type { Entry, ScanPage } from "../pkg/file_system_wasm.js";

interface SharedOperations {
  entry(path: string): Promise<Entry>;
  /** An absent entry gives `false`. */
  hasContent(path: string): Promise<boolean>;
  read(path: string): Promise<Uint8Array>;
  createFile(path: string): Promise<Entry>;
  write(path: string, data: Uint8Array): Promise<Entry>;
  /** Writes if the expected revision is current. Returns the new revision. */
  writeAt(
    path: string,
    expectedRevision: string,
    offset: bigint,
    data: Uint8Array
  ): Promise<string>;
  /** Resizes if the expected revision is current. Returns the new revision. */
  truncate(path: string, expectedRevision: string, length: bigint): Promise<string>;
  append(path: string, data: Uint8Array): Promise<void>;
  createDir(path: string): Promise<Entry>;
  list(path: string): Promise<Entry[]>;
  /** A limit of zero selects the default page size. */
  scan(path: string, cursor: string | undefined, limit: number): Promise<ScanPage>;
  delete(path: string): Promise<void>;
  retireFile(path: string): Promise<void>;
  rename(from: string, to: string): Promise<void>;
}

/**
 * The operations behind a `FileTransaction`. Reads include the staged writes. A call
 * fails with kind `rejected` if the root changed after the transaction started.
 */
export interface FileTransactionOperations extends SharedOperations {
  commit(): Promise<void>;
  rollback(): Promise<void>;
  /** Releases the transaction. Discards mutations that did not commit. */
  close(): void;
}

/**
 * The operations behind a `FileClient`. Implement this to adapt a remote File System,
 * then pass the adapter to `FileSystem.connect`. Reject with the `FileSystemError` kind
 * that the embedded File System gives for the same cause.
 */
export interface FileOperations extends SharedOperations {
  isDirectory(path: string): Promise<boolean>;
  revision(path: string): Promise<string>;
  /** Returns the byte length of the current revision. */
  localContentLen(path: string): Promise<bigint>;
  /** Starts a transaction at the current root revision. */
  begin(): Promise<FileTransactionOperations>;
  /** Releases the connection after the File System closes and its calls settle. */
  close?(): void;
}
