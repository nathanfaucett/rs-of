import { Database, type HistoryRecord } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type SqlSyncDestination, type VerifiedSqlSyncContext } from "./sql-first-upload";
type MergeStorage = Pick<StorageClient, "findSqlDatabaseByCreationKey" | "getStorageToken">;
export interface SqlMergeApproval {
    readonly destination: Readonly<SqlSyncDestination & {
        name: string | null | undefined;
    }>;
    /** Publish exactly this reviewed candidate. Approval can only be used once. */
    approve(database: Database, signal?: AbortSignal): Promise<void>;
    /** Release the private review without sending any local history. */
    decline(): void;
}
/** Blocks other initial operations, including when pending metadata is invalid. */
export declare function hasPendingSqlMerge(databaseName: string): boolean;
/** Capture one verified session and local database name without starting sync. */
export declare function createSqlMerge(context: VerifiedSqlSyncContext, storageAccess: MergeStorage, { creationKey, databaseName, records, validate, checkLocal, }: {
    creationKey: string;
    databaseName: string;
    records: readonly HistoryRecord[];
    /** Inspect an isolated SQL snapshot. Do not modify it or keep its handle. */
    validate: (stage: Database) => Promise<unknown>;
    checkLocal?: () => Promise<void>;
}): {
    pending(): {
        readonly status: "pending-merge";
        readonly committed: boolean;
        readonly canRetry: boolean;
    } | {
        readonly status: "merge-different-account";
        readonly committed?: never;
        readonly canRetry?: never;
    } | undefined;
    review(database: Database, signal?: AbortSignal): Promise<SqlMergeApproval | undefined>;
    retry(database: Database, signal?: AbortSignal): Promise<void>;
    resolve(database: Database, signal?: AbortSignal): Promise<boolean>;
};
export {};
//# sourceMappingURL=sql-merge.d.ts.map