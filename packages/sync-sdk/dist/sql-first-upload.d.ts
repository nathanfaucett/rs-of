import type { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import type { VerifiedSqlSyncContext } from "./sql-binding";
type UploadStorage = Pick<StorageClient, "findSqlDatabaseByCreationKey" | "ensureDatabase" | "getStorageToken">;
/** Capture a verified login and a destination for explicit approval. No I/O occurs here. */
export declare function createSqlFirstUpload(context: VerifiedSqlSyncContext, storageAccess: UploadStorage, { creationKey, name, databaseName, allowExisting, }: {
    creationKey: string;
    name: string;
    databaseName: string;
    allowExisting?: boolean;
}): {
    destination: Readonly<{
        issuer: string;
        storage: string;
        application: string;
        subject: string;
        name: string;
    }>;
    approve(database: Database, signal?: AbortSignal): Promise<void>;
};
export {};
//# sourceMappingURL=sql-first-upload.d.ts.map