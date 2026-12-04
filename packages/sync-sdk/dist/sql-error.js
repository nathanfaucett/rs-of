import { SyncClient, SyncError } from "@ofsdk/storage-sync-client";
export function sqlSyncError(cause) {
    return cause instanceof Error ? cause : new Error("SQL synchronization failed", { cause });
}
export function wasCancelled(cause) {
    return cause instanceof SyncError && cause.code === "cancelled";
}
/** Keep token errors for the SDK status callback, without changing the transport error contract. */
export function sqlSyncClient(options) {
    let tokenFailure;
    return {
        client: new SyncClient({
            ...options,
            async tokenProvider(signal) {
                tokenFailure = undefined;
                try {
                    return await options.tokenProvider(signal);
                }
                catch (cause) {
                    if (!signal?.aborted)
                        tokenFailure = { cause };
                    throw cause;
                }
            },
        }),
        error(cause) {
            return sqlSyncError(tokenFailure && cause instanceof SyncError && cause.code === "auth"
                ? tokenFailure.cause
                : cause);
        },
    };
}
//# sourceMappingURL=sql-error.js.map