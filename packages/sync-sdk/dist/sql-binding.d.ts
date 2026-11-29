import type { Database } from "@ofsdk/sql";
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
type Binding = {
    namespace: string;
    id: string;
    confirmationId: string;
    verification: [];
};
export type Receipt = {
    binding: Binding;
    loginState: string;
    clientId: string;
    creationKey: string;
};
export declare function sqlSyncNamespace({ issuer, storage, application, subject }: SqlSyncDestination): string;
export declare function encodeSqlSyncBinding(binding: Binding): Uint8Array;
export declare function nonempty(value: unknown): value is string;
export declare function isBinding(value: unknown): value is Binding;
export declare class InvalidSqlSyncBindingError extends Error {
    constructor(options?: ErrorOptions);
}
export declare function readSqlSyncBinding(database: Database): Promise<{
    tag: Uint8Array<ArrayBufferLike>;
    namespace: string;
    id: string;
    confirmationId: string;
    verification: [];
} | undefined>;
export {};
//# sourceMappingURL=sql-binding.d.ts.map