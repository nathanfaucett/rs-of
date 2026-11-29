import { type Receipt } from "./sql-binding";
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
/** Blocks other initial operations, including when pending metadata is invalid. */
export declare function hasPendingSqlMerge(databaseName: string): boolean;
export declare const uploadReceiptKey: (databaseName: string) => string;
export declare const memoryUploadReceipts: Map<string, Receipt>;
export declare function readUploadReceipt(key: string): Receipt | undefined;
export declare function requireNoPendingMerge(databaseName: string): void;
export declare function requireNoPendingUpload(databaseName: string): void;
export declare function requireNoPendingSqlOperation(databaseName: string, binding?: Receipt["binding"]): void;
//# sourceMappingURL=sql-pending.d.ts.map