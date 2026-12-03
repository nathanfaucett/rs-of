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
export declare function sqlSyncNamespace({ issuer, storage, application, subject }: SqlSyncDestination): string;
//# sourceMappingURL=sql-binding.d.ts.map