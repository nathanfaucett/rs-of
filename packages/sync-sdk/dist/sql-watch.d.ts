import type { Database } from "@ofsdk/sql";
import type { VerifiedSqlSyncContext } from "./sql-binding";
import { createSqlNamedSync, type NamedSqlSyncStorage, type SqlResourceSyncStatus } from "./sql-established-sync";
export type SqlNamedSyncStatus = SqlResourceSyncStatus | {
    status: "idle" | "connecting";
};
/** Watch a named database for one verified session without taking ownership of the database. */
export declare function watchSqlNamedSync(database: Database, context: VerifiedSqlSyncContext, storage: NamedSqlSyncStorage, { signal, onStatus, onLocalChange, ...options }: Omit<Parameters<typeof createSqlNamedSync>[3], "onStatus"> & {
    onStatus?: (state: SqlNamedSyncStatus) => void;
    onLocalChange?: () => void;
}): {
    close(): Promise<void>;
};
//# sourceMappingURL=sql-watch.d.ts.map