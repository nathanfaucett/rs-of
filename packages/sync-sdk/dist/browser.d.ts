import { type Observable } from "rxjs";
import type { DatabaseHandle, SyncConfig, SyncSDK, SyncState } from "./core";
export { SyncError } from "@ofsdk/storage-sync-client";
export { sqlSyncNamespace, type VerifiedSqlSyncContext } from "./sql-binding";
export { activateSqlSync, createSqlNamedSync, type NamedSqlSyncStorage, type SqlResourceSyncStatus, startSqlResourceSync, } from "./sql-established-sync";
export { createSqlFirstUpload } from "./sql-first-upload";
export { createSqlMerge, type SqlMergeApproval } from "./sql-merge";
export { hasPendingSqlMerge } from "./sql-pending";
export { createSqlRestore, type SqlRestoreApproval } from "./sql-restore";
export { createSqlResourceSync, type SqlResourceSync, type SqlResourceSyncOptions, } from "./sql-sync-lifecycle";
export { type SqlNamedSyncStatus, watchSqlNamedSync } from "./sql-watch";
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
/** Create sync SDK instance for browser */
export declare function createSync(config: SyncConfig): Promise<SyncSDK>;
//# sourceMappingURL=browser.d.ts.map