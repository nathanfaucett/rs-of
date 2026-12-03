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
export declare function readPending(key: string): Pending | undefined;
export declare function requireNoPendingMerge(key: string): void;
//# sourceMappingURL=sql-pending.d.ts.map