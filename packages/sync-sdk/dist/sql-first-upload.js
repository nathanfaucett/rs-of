import { SyncError } from "@ofsdk/storage-sync-client";
import { pendingKey, requireNoPendingMerge } from "./sql-pending";
import { createSqlResourceSync } from "./sql-sync-lifecycle";
/** Capture a verified login and a destination for explicit approval. No I/O occurs here. */
export function createSqlFirstUpload(context, storageAccess, { creationKey, name, databaseName, allowExisting = false, }) {
    const { issuer, storage, application, subject, checkActive } = context;
    const destination = Object.freeze({
        issuer,
        storage,
        application,
        subject,
        name,
    });
    const key = pendingKey(databaseName, context, creationKey);
    const replicaLock = `${databaseName}:storage-binding`;
    function requireDatabase(database) {
        if (database.storageName !== databaseName)
            throw new Error("This authorization is for a different local database.");
    }
    function requireActive(signal) {
        if (signal.aborted || !checkActive())
            throw new SyncError("cancelled", "Sign-in session ended");
    }
    return {
        destination,
        async approve(database, signal = new AbortController().signal) {
            await navigator.locks.request(replicaLock, { signal }, async () => {
                requireDatabase(database);
                requireActive(signal);
                requireNoPendingMerge(key);
                if (await database.initialRestoreIsEligible())
                    throw new Error("There is no local database to upload.");
                requireActive(signal);
                const current = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
                requireActive(signal);
                if (current && !allowExisting)
                    throw new Error("A database already exists for this name. Restore or merge it instead.");
                const { id } = current ?? (await storageAccess.ensureDatabase({ creationKey, name }, signal));
                requireActive(signal);
                const sync = createSqlResourceSync(database, {
                    storeId: id,
                    replicaId: crypto.randomUUID(),
                    creationEpoch: 0n,
                    schemaFingerprint: new Uint8Array(32),
                }, {
                    mode: "first-upload",
                    storageApiUrl: storage,
                    checkActive: () => !signal.aborted && checkActive(),
                    tokenProvider: (attempt) => storageAccess.getStorageToken("storage:sync", ["read", "write"], attempt),
                });
                const cancel = () => void sync.close();
                signal.addEventListener("abort", cancel, { once: true });
                try {
                    await sync.sync();
                    requireActive(signal);
                }
                finally {
                    signal.removeEventListener("abort", cancel);
                    await sync.close();
                }
            });
        },
    };
}
//# sourceMappingURL=sql-first-upload.js.map