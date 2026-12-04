import { SyncClient, type SyncClientOptions } from "@ofsdk/storage-sync-client";
export declare function sqlSyncError(cause: unknown): Error;
export declare function wasCancelled(cause: unknown): boolean;
/** Keep token errors for the SDK status callback, without changing the transport error contract. */
export declare function sqlSyncClient(options: SyncClientOptions): {
    client: SyncClient;
    error(cause: unknown): Error;
};
//# sourceMappingURL=sql-error.d.ts.map