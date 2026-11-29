import { Database } from "@ofsdk/sql";
import { SyncError } from "@ofsdk/storage-sync-client";
import { encodeSqlSyncBinding, readSqlSyncBinding, sqlSyncNamespace, } from "./sql-binding";
import { requireNoPendingSqlOperation } from "./sql-pending";
import { createSqlResourceSync } from "./sql-sync-lifecycle";
async function requirePristine(database) {
    if (await readSqlSyncBinding(database))
        throw new Error("This database already has a Storage destination.");
    if (!(await database.initialRestoreIsEligible()))
        throw new SyncError("destination-has-history", "Merge required: this browser has local history. No data was replaced.");
}
/** Capture one verified context and creation key. Review only reads the Catalog. */
export function createSqlRestore(context, storageAccess, { creationKey, databaseName, validate, }) {
    const { issuer, storage, application, subject, checkActive } = context;
    const source = { issuer, storage, application, subject };
    const namespace = sqlSyncNamespace(source);
    const replicaLock = `${databaseName}:storage-binding`;
    function requireActive(signal) {
        if (signal?.aborted || !checkActive())
            throw new SyncError("cancelled", "Sign-in session ended");
    }
    async function find(signal) {
        requireActive(signal);
        const resource = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
        requireActive(signal);
        return resource;
    }
    return {
        async review(signal) {
            const resource = await navigator.locks.request(replicaLock, signal ? { signal } : {}, () => {
                requireActive(signal);
                requireNoPendingSqlOperation(databaseName);
                return find(signal);
            });
            if (!resource)
                return;
            const { id, name } = resource;
            return {
                destination: Object.freeze({ ...source, name }),
                async approve(database, signal = new AbortController().signal) {
                    if (database.storageName !== databaseName)
                        throw new Error("This authorization is for a different local database.");
                    await navigator.locks.request(replicaLock, { signal }, async () => {
                        requireActive(signal);
                        await requirePristine(database);
                        requireNoPendingSqlOperation(databaseName);
                        if ((await find(signal))?.id !== id)
                            throw new Error("The remote Resource changed. Find it again before restoring.");
                        const canApply = () => !signal.aborted && checkActive();
                        const binding = encodeSqlSyncBinding({
                            namespace,
                            id,
                            confirmationId: crypto.randomUUID(),
                            verification: [],
                        });
                        const stage = await Database.inMemory();
                        const sync = createSqlResourceSync(stage, {
                            storeId: id,
                            replicaId: crypto.randomUUID(),
                            creationEpoch: 0n,
                            schemaFingerprint: new Uint8Array(32),
                        }, {
                            mode: "first-restore",
                            localTag: binding,
                            storageApiUrl: storage,
                            checkActive: canApply,
                            tokenProvider: (attempt) => storageAccess.getStorageToken("storage:sync", ["read"], attempt),
                        });
                        const cancel = () => void sync.close();
                        signal.addEventListener("abort", cancel, { once: true });
                        try {
                            // Use a known-empty revision, not a local snapshot that might already contain writes.
                            const empty = await stage.historyRevision();
                            requireActive(signal);
                            await sync.sync();
                            const restored = await stage.historyRevision();
                            requireActive(signal);
                            await validate?.(stage);
                            requireActive(signal);
                            try {
                                await database.publishLocalHistory(stage, empty, restored, binding, canApply);
                            }
                            catch (cause) {
                                requireActive(signal);
                                await requirePristine(database);
                                throw cause;
                            }
                        }
                        finally {
                            signal.removeEventListener("abort", cancel);
                            await sync.close();
                            stage.close();
                        }
                    });
                },
            };
        },
    };
}
//# sourceMappingURL=sql-restore.js.map