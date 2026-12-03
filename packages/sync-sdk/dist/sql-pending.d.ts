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
export declare const pendingKey: (databaseName: string) => string;
export declare function readPending(key: string): Pending | undefined;
export declare function hasPendingSqlMerge(databaseName: string): boolean;
export declare function requireNoPendingMerge(databaseName: string): void;
export declare function requireNoPendingSqlOperation(databaseName: string): void;
//# sourceMappingURL=sql-pending.d.ts.map