import { SyncClient, type SyncClientOptions, SyncError } from "@ofsdk/storage-sync-client";

export function sqlSyncError(cause: unknown): Error {
  return cause instanceof Error ? cause : new Error("SQL synchronization failed", { cause });
}

export function wasCancelled(cause: unknown): boolean {
  return cause instanceof SyncError && cause.code === "cancelled";
}

/** Keep token errors for the SDK status callback, without changing the transport error contract. */
export function sqlSyncClient(options: SyncClientOptions) {
  let tokenFailure: { cause: unknown } | undefined;
  return {
    client: new SyncClient({
      ...options,
      async tokenProvider(signal) {
        tokenFailure = undefined;
        try {
          return await options.tokenProvider(signal);
        } catch (cause) {
          if (!signal?.aborted) tokenFailure = { cause };
          throw cause;
        }
      },
    }),
    error(cause: unknown): Error {
      return sqlSyncError(
        tokenFailure && cause instanceof SyncError && cause.code === "auth"
          ? tokenFailure.cause
          : cause
      );
    },
  };
}
