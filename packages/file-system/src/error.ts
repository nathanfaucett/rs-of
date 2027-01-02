import type { FileSystemError, FileSystemErrorKind, SyncError } from "../pkg/file_system_wasm.js";

const kinds: Record<FileSystemErrorKind, true> = {
  validation: true,
  rejected: true,
  denied: true,
  unsupported: true,
  "limit-exceeded": true,
  storage: true,
  timeout: true,
  connect: true,
  transport: true,
  protocol: true,
  internal: true,
};

/** A commit deadline expired before the remote outcome was known. */
export interface CommitError extends FileSystemError {
  readonly kind: "timeout";
  readonly outcome: "unknown";
}

export function failure(kind: FileSystemErrorKind, message: string, options?: ErrorOptions) {
  return Object.assign(new Error(message, options), { kind });
}

export function isFileSystemError(error: unknown): error is FileSystemError {
  return (
    error instanceof Error &&
    "kind" in error &&
    typeof error.kind === "string" &&
    Object.hasOwn(kinds, error.kind)
  );
}

/** Gives every rejection of an operation a stable category. */
export function asFileSystemError(error: unknown): FileSystemError {
  if (isFileSystemError(error)) return error;
  const message = error instanceof Error ? error.message : String(error);
  return failure("internal", message, { cause: error });
}

/** Marks a rejected call of a closed or busy attachment as terminal or retryable. */
export function asSyncError(error: unknown): SyncError {
  const known = asFileSystemError(error);
  return "retryable" in known
    ? (known as SyncError)
    : Object.assign(known, { retryable: false as boolean });
}
