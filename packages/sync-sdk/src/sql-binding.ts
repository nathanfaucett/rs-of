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

export function sqlSyncNamespace({ issuer, storage, application, subject }: SqlSyncDestination) {
  return JSON.stringify([issuer, storage, application, subject]);
}
