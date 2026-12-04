import { EventEmitter } from "node:events";
import { type Observable } from "rxjs";
import type { DatabaseHandle, SyncConfig, SyncSDK, SyncState } from "./core";
/** Node.js sync SDK implementation */
export declare class NodeSyncSDK extends EventEmitter implements SyncSDK {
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
    /** Remote KV catalog access only. */
    kv: {
        open: (storeId: string, signal?: AbortSignal) => Promise<import("@ofsdk/storage-client").DatabaseDetailResponse>;
        create: (name?: string, signal?: AbortSignal) => Promise<import("@ofsdk/storage-client").DatabaseResource>;
        list: (signal?: AbortSignal) => Promise<import("@ofsdk/storage-client").DatabaseResource[]>;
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
/** Create sync SDK instance for Node.js */
export declare function createSync(config: SyncConfig): Promise<SyncSDK>;
//# sourceMappingURL=node.d.ts.map