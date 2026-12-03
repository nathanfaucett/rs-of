import type { Database, HistoryRecord } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type StoreIdentity } from "@ofsdk/storage-sync-client";
import type { VerifiedSqlSyncContext } from "./sql-binding";
import { type SqlResourceSync, type SqlResourceSyncOptions } from "./sql-sync-lifecycle";
/** Resolve the named Resource in the current namespace, then start exchange. */
export declare function activateSqlSync(database: Database, context: VerifiedSqlSyncContext, storageAccess: Pick<StorageClient, "findSqlDatabaseByCreationKey" | "getStorageToken">, { creationKey, signal, onStatus, }: {
    creationKey: string;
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
 * Start commit-driven exchange for a Resource resolved from the current session.
 * The caller owns the database and must close sync on teardown or a session change.
 */
export declare function startSqlResourceSync(database: Database, identity: StoreIdentity, options: Omit<SqlResourceSyncOptions, "mode"> & {
    onStatus?(state: SqlResourceSyncStatus): void;
    signal?: AbortSignal;
    /** Let the owner serialize each exchange with other operations on the same replica. */
    runExclusive?(run: () => Promise<void>, signal: AbortSignal): Promise<void>;
}): SqlResourceSync;
export type NamedSqlSyncStorage = Pick<StorageClient, "findSqlDatabaseByCreationKey" | "ensureDatabase" | "getStorageToken">;
export declare function createSqlNamedSync(database: Database, context: VerifiedSqlSyncContext, storage: NamedSqlSyncStorage, { creationKey, databaseName, name, records, validate, signal, onStatus, }: {
    creationKey: string;
    databaseName: string;
    name: string;
    records: readonly HistoryRecord[];
    validate: (stage: Database) => Promise<unknown>;
    signal?: AbortSignal;
    onStatus?: (state: SqlResourceSyncStatus) => void;
}): Promise<{
    sync?: SqlResourceSync;
    restored: boolean;
}>;
//# sourceMappingURL=sql-established-sync.d.ts.map