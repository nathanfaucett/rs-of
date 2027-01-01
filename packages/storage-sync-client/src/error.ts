type SyncErrorCode =
  | "auth"
  | "protocol"
  | "transport"
  | "unavailable"
  | "cancelled"
  | "destination-has-history"
  | "destination-changed"
  | "publication-already-used";

export class SyncError extends Error {
  readonly code: SyncErrorCode;
  constructor(code: SyncErrorCode, message: string) {
    super(message);
    this.name = "SyncError";
    this.code = code;
  }
}
export function serverAbort(reason: number): SyncError {
  if (reason === 4)
    return new SyncError("destination-has-history", "Sync destination already has history");
  if (reason === 5)
    return new SyncError("destination-changed", "Sync destination revision changed");
  if (reason === 6)
    return new SyncError("publication-already-used", "Check the original publication receipt");
  return new SyncError(
    reason === 0 ? "auth" : reason === 1 ? "unavailable" : "protocol",
    reason === 0
      ? "Sync authorization rejected"
      : reason === 1
        ? "Sync backend unavailable"
        : "Sync server rejected the protocol"
  );
}

/**
 * Classifies a failed token request. Only an outage is retryable, and an HTTP status decides
 * before its causes. The error omits the cause, which can contain credentials.
 */
export function tokenFailure(cause: unknown): SyncError {
  let code: SyncErrorCode = "auth";
  for (let current = cause; current instanceof Error; current = current.cause) {
    const {
      status,
      response,
      details,
      code: reason,
    } = current as Error & {
      status?: unknown;
      response?: { status?: unknown };
      details?: { status?: unknown };
      code?: unknown;
    };
    const http = status ?? response?.status ?? details?.status;
    if (typeof http === "number") {
      if (http >= 500 || http === 408 || http === 429) code = "unavailable";
      break;
    }
    if (
      current instanceof TypeError ||
      current.name === "TimeoutError" ||
      reason === "NETWORK_ERROR" ||
      reason === "NETWORK_TIMEOUT"
    ) {
      code = "unavailable";
      break;
    }
  }
  return new SyncError(code, "Could not obtain sync access token");
}
