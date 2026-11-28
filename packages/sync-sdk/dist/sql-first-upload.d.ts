import type { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
export type SqlSyncDestination = {
    issuer: string;
    storage: string;
    application: string;
    subject: string;
};
export type VerifiedSqlSyncContext = SqlSyncDestination & {
    clientId: string;
    loginState: string;
    checkActive: () => boolean;
};
type UploadStorage = Pick<StorageClient, "findSqlDatabaseByCreationKey" | "listSqlDatabases" | "ensureDatabase" | "getStorageToken">;
type Binding = {
    namespace: string;
    id: string;
    confirmationId: string;
    verification: string[];
};
export declare function sqlSyncNamespace({ issuer, storage, application, subject }: SqlSyncDestination): string;
export declare function encodeSqlSyncBinding(binding: Binding): Uint8Array;
export declare class InvalidSqlSyncBindingError extends Error {
    constructor(options?: ErrorOptions);
}
export declare function readSqlSyncBinding(database: Database): Promise<{
    tag: Uint8Array<ArrayBufferLike>;
    namespace: string;
    id: string;
    confirmationId: string;
    verification: string[];
} | undefined>;
export declare class BindingSaveError extends Error {
}
/** Capture a verified login and a destination for explicit approval. No I/O occurs here. */
export declare function createSqlFirstUpload(context: VerifiedSqlSyncContext, storageAccess: UploadStorage, { creationKey, name, databaseName, checkLocal, }: {
    creationKey: string;
    name: string;
    databaseName: string;
    checkLocal?: () => Promise<void>;
}): {
    destination: Readonly<{
        issuer: string;
        storage: string;
        application: string;
        subject: string;
        name: string;
    }>;
    hasPendingSave: () => boolean;
    clearReceipt: () => void;
    retrySave(database: Database, signal?: AbortSignal): Promise<void>;
    approve(database: Database, signal?: AbortSignal): Promise<void>;
};
export {};
//# sourceMappingURL=sql-first-upload.d.ts.map