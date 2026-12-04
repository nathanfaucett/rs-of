import { type SqlSyncDestination } from "./sql-binding";
export type Pending = {
    namespace: string;
    creationKey: string;
    loginState: string;
    clientId: string;
    id: string;
    operation: string;
    local: string;
    remote: string;
    candidate: string;
    committed: boolean;
};
export declare const pendingKey: (databaseName: string, destination: SqlSyncDestination, creationKey: string) => string;
export declare function readPending(name: string, key: string): Promise<Pending | undefined>;
export declare function savePending(name: string, key: string, pending: Pending): Promise<void>;
export declare function removePending(name: string, key: string, operation: string): Promise<void>;
export declare function requireNoPendingMerge(name: string, key: string): Promise<void>;
//# sourceMappingURL=sql-pending.d.ts.map