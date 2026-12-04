import { type Database } from "@ofsdk/sql";
import { type AttachOptions, type StoreIdentity, type SyncClient, type SyncClientOptions } from "@ofsdk/storage-sync-client";
import { sqlSyncError } from "./sql-error";
interface LifecycleCallbacks {
    connecting(): void;
    synced(): void;
    failed(error: Error): void;
}
type SqlSyncOptions = SyncClientOptions & Pick<AttachOptions, "checkActive">;
/** Use established after the caller has resolved an existing Resource identity. */
export type SqlResourceSyncOptions = SqlSyncOptions & ({
    mode: "first-upload" | "established";
} | {
    mode: "first-restore";
    localTag: Uint8Array;
});
export interface SqlResourceSync {
    /** Exchange SQL history. First upload resolves only after Storage confirms publication. */
    sync(): Promise<void>;
    /** Cancel and await the exchange without closing the caller's database. */
    close(): Promise<void>;
}
/** Bind an already-open database to one Resource without starting sync or taking ownership. */
export declare function createSqlResourceSync(database: Database, identity: StoreIdentity, options: SqlResourceSyncOptions): SqlResourceSync;
/** Owns one handle's attach, transport, deadline, and close lifecycle. */
export declare class SqlSyncLifecycle implements SqlResourceSync {
    private active;
    private closed;
    private readonly database;
    private readonly client;
    private readonly identity;
    private readonly callbacks;
    private readonly mode;
    private readonly localTag;
    private readonly error;
    private readonly checkActive;
    constructor(database: Database, client: SyncClient, identity: StoreIdentity, callbacks: LifecycleCallbacks | undefined, mode?: SqlResourceSyncOptions["mode"], localTag?: Uint8Array, checkActive?: AttachOptions["checkActive"], error?: typeof sqlSyncError);
    sync(): Promise<void>;
    close(): Promise<void>;
    private run;
}
export {};
//# sourceMappingURL=sql-sync-lifecycle.d.ts.map