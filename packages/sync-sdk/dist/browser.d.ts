import { Database } from "@ofsdk/sql";
import { type StoreIdentity, type SyncClientOptions } from "@ofsdk/storage-sync-client";
import { type Observable } from "rxjs";
import type { DatabaseHandle, SyncConfig, SyncSDK, SyncState } from "./core";
export { SyncError } from "@ofsdk/storage-sync-client";
export { activateSqlSync, type SqlResourceSyncStatus, startSqlResourceSync, } from "./sql-established-sync";
export { BindingSaveError, createSqlFirstUpload, encodeSqlSyncBinding, InvalidSqlSyncBindingError, readSqlSyncBinding, sqlSyncNamespace, type VerifiedSqlSyncContext, } from "./sql-first-upload";
export { createSqlMerge, hasPendingSqlMerge, type SqlMergeApproval } from "./sql-merge";
export { createSqlRestore, type SqlRestoreApproval } from "./sql-restore";
export { createSqlResourceSync, type SqlResourceSync, type SqlResourceSyncOptions, } from "./sql-sync-lifecycle";
/** Browser sync SDK implementation */
export declare class BrowserSyncSDK implements SyncSDK {
    private storageClient;
    private config;
    private databases;
    private _globalState$;
    readonly state$: Observable<SyncState>;
    constructor(config: SyncConfig);
    /** SQL database sync */
    sql: {
        open: (databaseId: string) => Promise<DatabaseHandle>;
        create: (name: string) => Promise<DatabaseHandle>;
        list: () => Promise<{
            id: string;
            name: string | null;
        }[]>;
    };
    private openOwnedSqlHandle;
    /** Remote KV stores are not supported. */
    kv: {
        open: (storeId: string) => Promise<never>;
        create: (name: string) => Promise<never>;
        list: () => Promise<never>;
    };
    /** Remote filesystem catalog access only. */
    fs: {
        open: (_fsId: string) => Promise<never>;
        create: (_name: string) => Promise<never>;
        list: () => Promise<{
            id: string;
            name: string | null;
        }[]>;
    };
    close(): Promise<void>;
}
/**
 * Wrap a caller-owned database for an established replica of the given Storage Resource.
 * This does not open storage, authorize, or start sync. Explicit `sync()` is bidirectional
 * and must not be used for first upload or to join independent histories. `close()`
 * stops this handle's sync without closing the original database.
 */
export declare function createEstablishedSqlHandle(database: Database, identity: StoreIdentity, options: SyncClientOptions): DatabaseHandle;
/** Create sync SDK instance for browser */
export declare function createSync(config: SyncConfig): Promise<SyncSDK>;
//# sourceMappingURL=browser.d.ts.map