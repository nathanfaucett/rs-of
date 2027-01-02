/**
 * @ofsdk/file-system - TypeScript wrapper for the offs WASM file system
 *
 * Provides a typed, Promise-based API for offline-first file system operations
 * in the browser, using OPFS for content and IndexedDB for metadata.
 */

export type {
  ContentCandidate,
  ContentSelection,
  Entry,
  FileMeta,
  FileSystemError,
  FileSystemErrorKind,
  FileSystemFrameTransport as SyncTransport,
  Residency,
  ScanPage,
  SyncError,
} from "../pkg/file_system_wasm.js";
export type { FileClient } from "./client.js";
export type { CommitError } from "./error.js";
export { FileSystem } from "./file-system.js";
export type { FileOperations, FileTransactionOperations } from "./operations.js";
export type { SyncAttachment, SyncRole } from "./sync.js";
export type { FileTransaction } from "./transaction.js";
