import { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type SqlSyncDestination, type VerifiedSqlSyncContext } from "./sql-first-upload";
type RestoreStorage = Pick<StorageClient, "findSqlDatabaseByCreationKey" | "getStorageToken">;
export interface SqlRestoreApproval {
    readonly destination: Readonly<SqlSyncDestination & {
        name: string | null | undefined;
    }>;
    approve(database: Database, signal?: AbortSignal): Promise<void>;
}
/** Capture one verified context and creation key. Review only reads the Catalog. */
export declare function createSqlRestore(context: VerifiedSqlSyncContext, storageAccess: RestoreStorage, { creationKey, databaseName, checkLocal, validate, }: {
    creationKey: string;
    databaseName: string;
    checkLocal?: () => Promise<void>;
    /** Inspect the private restored history before it can be saved locally. */
    validate?: (staged: Database) => Promise<unknown>;
}): {
    review(signal?: AbortSignal): Promise<SqlRestoreApproval | undefined>;
};
export {};
//# sourceMappingURL=sql-restore.d.ts.map