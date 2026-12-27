import { OidcClientError } from "@ofsdk/oidc-client";
import { StorageOperationError, StorageUnavailableError } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";

export function syncFailure(cause: unknown): "access" | "transient" | "other" {
  if (cause instanceof StorageOperationError) {
    if ([401, 403, 404, 410].includes(cause.status)) return "access";
    if (cause.status >= 500 || [408, 429].includes(cause.status)) return "transient";
  }
  const identityFailure = cause instanceof Error ? (cause.cause ?? cause) : cause;
  if (identityFailure instanceof OidcClientError) {
    if (["NETWORK_TIMEOUT", "NETWORK_ERROR"].includes(identityFailure.code)) return "transient";
    const status = identityFailure.details?.status;
    if (status !== undefined && (status >= 500 || [408, 429].includes(status))) return "transient";
  }
  if (cause instanceof SyncError) {
    if (cause.code === "auth") return "access";
    if (cause.code !== "protocol" && cause.code !== "cancelled") return "transient";
  }
  if (
    cause instanceof StorageUnavailableError ||
    (cause instanceof DOMException && cause.name === "TimeoutError")
  )
    return "transient";
  return "other";
}

export function waitForSyncRetry(retries: number, signal: AbortSignal): Promise<void> | undefined {
  if (retries >= 8 || signal.aborted) return;
  const delay = Math.min(250 * 2 ** retries, 30_000);
  return new Promise<void>((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      signal.removeEventListener("abort", finish);
      resolve();
    };
    const timer = setTimeout(finish, delay * (0.5 + Math.random() * 0.5));
    signal.addEventListener("abort", finish, { once: true });
  });
}
