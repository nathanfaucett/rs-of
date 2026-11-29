import type { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type StoreIdentity } from "@ofsdk/storage-sync-client";
import { type VerifiedSqlSyncContext } from "./sql-binding";
import { type SqlResourceSync, type SqlResourceSyncOptions } from "./sql-sync-lifecycle";
/** Explicitly activate exchange for the current verified binding. The database stays caller-owned. */
export declare function activateSqlSync(database: Database, context: VerifiedSqlSyncContext, storageAccess: Pick<StorageClient, "getStorageToken">, { signal, onStatus, }?: {
    signal?: AbortSignal;
    onStatus?: (state: SqlResourceSyncStatus) => void;
}): Promise<SqlResourceSync>;
export type SqlResourceSyncStatus = {
    status: "syncing" | "synced";
} | {
    status: "error";
    error: Error;
};
/**
 * Start commit-driven exchange for an explicitly activated, established binding.
 * The caller owns the database and must close sync on detachment or a session change.
 */
export declare function startSqlResourceSync(database: Database, identity: StoreIdentity, options: Omit<SqlResourceSyncOptions, "mode"> & {
    onStatus?(state: SqlResourceSyncStatus): void;
    signal?: AbortSignal;
    /** Let the owner serialize each exchange with other operations on the same replica. */
    runExclusive?(run: () => Promise<void>, signal: AbortSignal): Promise<void>;
}): SqlResourceSync;
//# sourceMappingURL=sql-established-sync.d.ts.map