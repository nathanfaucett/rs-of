import { SyncError } from "@ofsdk/storage-sync-client";
import { encodeSqlSyncBinding, readSqlSyncBinding, sqlSyncNamespace, } from "./sql-binding";
import { memoryUploadReceipts, readUploadReceipt, requireNoPendingMerge, uploadReceiptKey, } from "./sql-pending";
import { createSqlResourceSync } from "./sql-sync-lifecycle";
export class BindingSaveError extends Error {
}
/** Capture a verified login and a destination for explicit approval. No I/O occurs here. */
export function createSqlFirstUpload(context, storageAccess, { creationKey, name, databaseName, }) {
    const { issuer, storage, application, subject, loginState, clientId, checkActive } = context;
    const destination = Object.freeze({ issuer, storage, application, subject, name });
    const namespace = sqlSyncNamespace(destination);
    const replicaLock = `${databaseName}:storage-binding`;
    const receiptKey = uploadReceiptKey(databaseName);
    let reviewedId;
    const owns = (receipt) => receipt.loginState === loginState &&
        receipt.clientId === clientId &&
        receipt.creationKey === creationKey &&
        receipt.binding.namespace === namespace;
    function clearReceipt() {
        try {
            const receipt = readUploadReceipt(receiptKey);
            if (!receipt || !owns(receipt))
                return;
            memoryUploadReceipts.delete(receiptKey);
            localStorage.removeItem(receiptKey);
        }
        catch {
            // Do not erase invalid metadata or let a storage failure prevent sign-out.
        }
    }
    function requireDatabase(database) {
        if (database.storageName !== databaseName)
            throw new Error("This authorization is for a different local database.");
    }
    function requireActive(signal) {
        if (signal.aborted || !checkActive())
            throw new SyncError("cancelled", "Sign-in session ended");
    }
    async function save(database, signal) {
        requireActive(signal);
        requireNoPendingMerge(databaseName);
        const receipt = readUploadReceipt(receiptKey);
        if (!receipt || !owns(receipt))
            throw new BindingSaveError("There is no verified upload to save for this login session.");
        const canSave = () => !signal.aborted && checkActive();
        try {
            if (await database.replaceInitialRestoreTag(undefined, encodeSqlSyncBinding(receipt.binding), canSave)) {
                clearReceipt();
                requireActive(signal);
                return;
            }
        }
        catch (cause) {
            requireActive(signal);
            throw new BindingSaveError("Storage confirmed publication, but the local binding could not be saved. Retry the local save.", { cause });
        }
        throw new BindingSaveError("Storage confirmed publication, but a competing local binding was kept.");
    }
    return {
        destination,
        hasPendingSave() {
            if (!checkActive())
                return false;
            const receipt = readUploadReceipt(receiptKey);
            return receipt !== undefined && owns(receipt);
        },
        clearReceipt() {
            return navigator.locks.request(replicaLock, {}, clearReceipt).catch(() => { });
        },
        async retrySave(database, signal = AbortSignal.timeout(2_000)) {
            await navigator.locks.request(replicaLock, { signal }, () => {
                requireDatabase(database);
                return save(database, signal);
            });
        },
        async approve(database, signal = new AbortController().signal) {
            await navigator.locks.request(replicaLock, { signal }, async () => {
                requireDatabase(database);
                requireActive(signal);
                if (await readSqlSyncBinding(database))
                    throw new Error("This database already has a Storage destination.");
                requireNoPendingMerge(databaseName);
                const pending = readUploadReceipt(receiptKey);
                if (pending)
                    throw new BindingSaveError(owns(pending)
                        ? "Storage confirmed publication. Retry the pending local save."
                        : "A pending upload belongs to another sign-in. No upload was started.");
                if (await database.initialRestoreIsEligible())
                    throw new Error("There is no local database to upload.");
                requireActive(signal);
                const current = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
                requireActive(signal);
                if (reviewedId && current?.id !== reviewedId)
                    throw new Error("The Storage destination changed. First upload was not started.");
                if (current)
                    reviewedId = current.id;
                const databases = await storageAccess.listSqlDatabases(signal);
                requireActive(signal);
                if (databases.some(({ id }) => id !== current?.id))
                    throw new Error("This account has another SQL Resource. First upload was not started.");
                const { id } = current ?? (await storageAccess.ensureDatabase({ creationKey, name }, signal));
                requireActive(signal);
                reviewedId = id;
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
                    const receipt = {
                        binding: { namespace, id, confirmationId: crypto.randomUUID(), verification: [] },
                        loginState,
                        clientId,
                        creationKey,
                    };
                    try {
                        localStorage.setItem(receiptKey, JSON.stringify(receipt));
                        memoryUploadReceipts.delete(receiptKey);
                    }
                    catch {
                        memoryUploadReceipts.set(receiptKey, receipt);
                    }
                    await save(database, signal);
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