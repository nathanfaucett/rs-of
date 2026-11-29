import { Database, JsSqlSyncTransport } from "@ofsdk/sql";
import { SyncClient, SyncError } from "@ofsdk/storage-sync-client";
import { encodeSqlSyncBinding, readSqlSyncBinding, sqlSyncNamespace, } from "./sql-first-upload";
const pendingKey = (databaseName) => `${databaseName}:storage-binding:pending-merge`;
const candidateName = (key, operation) => `${key}:${operation}`;
const uuid = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i;
const hash = /^[\da-f]{64}$/;
const nonempty = (value) => typeof value === "string" && value.length > 0;
const encode = (bytes) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
const decode = (value) => Uint8Array.from(value.match(/../g) ?? [], (byte) => Number.parseInt(byte, 16));
function readPending(key) {
    const raw = localStorage.getItem(key);
    if (raw === null)
        return;
    try {
        const value = JSON.parse(raw);
        const parts = JSON.parse(value.namespace);
        if (Object.keys(value).length === 10 &&
            Array.isArray(parts) &&
            parts.length === 4 &&
            parts.every(nonempty) &&
            JSON.stringify(parts) === value.namespace &&
            [value.creationKey, value.clientId, value.loginState].every(nonempty) &&
            [value.id, value.operation].every((id) => typeof id === "string" && uuid.test(id)) &&
            [value.local, value.remote, value.candidate].every((rev) => typeof rev === "string" && hash.test(rev)) &&
            typeof value.committed === "boolean")
            return value;
    }
    catch {
        // Invalid active metadata must never be treated as absence.
    }
    throw new Error("Invalid pending merge. Your data is still local.");
}
/** Blocks other initial operations, including when pending metadata is invalid. */
export function hasPendingSqlMerge(databaseName) {
    return readPending(pendingKey(databaseName)) !== undefined;
}
async function exchangeHistory(database, session, checkActive) {
    try {
        await database.synchronizeHistory(new JsSqlSyncTransport({
            async send(bytes) {
                if (!checkActive())
                    throw new SyncError("cancelled", "Sign-in session ended");
                session.send(bytes);
            },
            receive: () => session.receive(),
        }), undefined, () => !session.failure && checkActive());
    }
    catch (cause) {
        throw session.failure ?? cause;
    }
}
/** Capture one verified session and local database name without starting sync. */
export function createSqlMerge(context, storageAccess, { creationKey, databaseName, records, validate, checkLocal, }) {
    const { issuer, storage, application, subject, clientId, loginState, checkActive } = context;
    const destination = { issuer, storage, application, subject };
    const namespace = sqlSyncNamespace(destination);
    const key = pendingKey(databaseName);
    const lock = `${databaseName}:storage-binding`;
    const matches = (pending) => pending.namespace === namespace && pending.creationKey === creationKey;
    const owns = (pending) => matches(pending) && pending.loginState === loginState && pending.clientId === clientId;
    const save = (pending) => localStorage.setItem(key, JSON.stringify(pending));
    const active = (signal) => !signal?.aborted && checkActive();
    const requireActive = (signal) => {
        if (!active(signal))
            throw new SyncError("cancelled", "Sign-in session ended");
    };
    async function find(signal) {
        requireActive(signal);
        const resource = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
        requireActive(signal);
        return resource;
    }
    async function run(database, signal, action) {
        if (database.storageName !== databaseName)
            throw new Error("This merge is for a different local database.");
        return navigator.locks.request(lock, signal ? { signal } : {}, async () => {
            requireActive(signal);
            if (await readSqlSyncBinding(database))
                throw new Error("This database already has a Storage destination.");
            requireActive(signal);
            return action();
        });
    }
    function connection(id, write, cancellation) {
        requireActive(cancellation);
        const timeout = AbortSignal.timeout(135_000);
        const signal = cancellation ? AbortSignal.any([cancellation, timeout]) : timeout;
        return {
            client: new SyncClient({
                storageApiUrl: storage,
                tokenProvider: (attempt) => storageAccess.getStorageToken("storage:sync", write ? ["read", "write"] : ["read"], attempt),
            }),
            attach: {
                identity: {
                    storeId: id,
                    replicaId: crypto.randomUUID(),
                    creationEpoch: 0n,
                    schemaFingerprint: new Uint8Array(32),
                },
                signal,
                checkActive: () => active(signal),
            },
        };
    }
    async function pull(id, signal, inspect) {
        const snapshot = await Database.inMemory();
        try {
            const { client, attach } = connection(id, false, signal);
            const session = await client.attachRevisionedPull(attach);
            try {
                await exchangeHistory(snapshot, session, attach.checkActive);
                const pinned = encode(await session.waitForSnapshotRevision());
                if (encode(await snapshot.historyRevision()) !== pinned)
                    throw new Error("The remote snapshot did not match its history revision.");
                requireActive(attach.signal);
                return await inspect(snapshot, pinned);
            }
            finally {
                session.close();
            }
        }
        finally {
            snapshot.close();
        }
    }
    async function requireLocal(database, local, committed = false) {
        if (!(await database.initialRestoreTag()) && encode(await database.historyRevision()) === local)
            return;
        throw new Error(committed
            ? "Storage committed the merge, but this browser changed. Your current local data was kept."
            : "Local history changed. This merge cannot send or replace your current local data.");
    }
    async function requireRemote(id, remote, signal) {
        if ((await find(signal))?.id !== id)
            throw new Error("The remote Resource changed. Find it again before merging.");
        await pull(id, signal, async (_snapshot, revision) => {
            if (revision !== remote)
                throw new SyncError("destination-changed", "Remote history changed. Find the remote database again before merging.");
        });
    }
    async function retain(pending, stage, signal) {
        const name = candidateName(key, pending.operation);
        const saved = await Database.open(name);
        let retained = false;
        try {
            await saved.publishLocalHistory(stage, await saved.historyRevision(), decode(pending.candidate), new TextEncoder().encode(pending.operation), () => active(signal));
            requireActive(signal);
            save(pending);
            retained = true;
        }
        finally {
            saved.close();
            if (!retained)
                indexedDB.deleteDatabase(`ofdb:sql:${name}`);
        }
    }
    async function reopen(pending) {
        const saved = await Database.open(candidateName(key, pending.operation));
        try {
            const tag = await saved.initialRestoreTag();
            if (!tag || new TextDecoder().decode(tag) !== pending.operation)
                throw new Error("The saved merge candidate is unavailable. No new history was sent.");
            const stage = await saved.stageHistory(saved, records);
            try {
                if (encode(await stage.historyRevision()) !== pending.candidate)
                    throw new Error("The saved merge candidate changed. No new history was sent.");
                return stage;
            }
            catch (cause) {
                stage.close();
                throw cause;
            }
        }
        finally {
            saved.close();
        }
    }
    const publication = (pending) => ({
        operation: pending.operation,
        expected: decode(pending.remote),
        candidate: decode(pending.candidate),
    });
    async function checkReceipt(pending, signal) {
        const { client, attach } = connection(pending.id, true, signal);
        const committed = await client.checkPublication({
            ...attach,
            publication: publication(pending),
        });
        requireActive(attach.signal);
        if (pending.committed && !committed)
            throw new Error("The prior Storage receipt is no longer available. No history was sent.");
        if (committed && !pending.committed)
            save({ ...pending, committed });
        return committed;
    }
    async function publish(database, pending, stage, committed, signal) {
        const tuple = publication(pending);
        await requireLocal(database, pending.local, committed);
        requireActive(signal);
        if (!committed) {
            const { client, attach } = connection(pending.id, true, signal);
            const session = await client.attachComparePublish({ ...attach, publication: tuple });
            try {
                await requireLocal(database, pending.local);
                await exchangeHistory(stage, session, attach.checkActive);
                await session.waitForPublish();
                requireActive(attach.signal);
                save({ ...pending, committed: true });
            }
            finally {
                session.close();
            }
        }
        try {
            await database.publishLocalHistory(stage, decode(pending.local), tuple.candidate, encodeSqlSyncBinding({
                namespace,
                id: pending.id,
                confirmationId: pending.operation,
                verification: [],
            }), () => active(signal));
        }
        catch (cause) {
            requireActive(signal);
            await requireLocal(database, pending.local, true);
            throw new Error("Storage committed the merge, but the local merge was not saved. Retry the pending merge.", { cause });
        }
        try {
            localStorage.removeItem(key);
        }
        catch {
            // The live binding is already committed and takes precedence over pending metadata.
            return;
        }
        indexedDB.deleteDatabase(`ofdb:sql:${candidateName(key, pending.operation)}`);
    }
    return {
        pending() {
            const pending = readPending(key);
            if (!pending)
                return;
            return matches(pending)
                ? {
                    status: "pending-merge",
                    committed: pending.committed,
                    canRetry: owns(pending),
                }
                : { status: "merge-different-account" };
        },
        async review(database, signal) {
            return run(database, signal, async () => {
                if (readPending(key))
                    throw new Error("Resolve the pending merge first.");
                await checkLocal?.();
                const resource = await find(signal);
                if (!resource)
                    return;
                const { id, name } = resource;
                if (await database.initialRestoreIsEligible())
                    throw new Error("Restore the remote database before starting a merge.");
                const local = encode(await database.historyRevision());
                return pull(id, signal, async (snapshot, remote) => {
                    await validate(snapshot);
                    if (encode(await snapshot.historyRevision()) !== remote)
                        throw new Error("Validation changed the remote snapshot.");
                    let reviewed = await database.stageHistory(snapshot, records);
                    try {
                        const candidate = encode(await reviewed.historyRevision());
                        await validate(reviewed);
                        if (encode(await reviewed.historyRevision()) !== candidate)
                            throw new Error("Validation changed the merge candidate.");
                        await requireLocal(database, local);
                        requireActive(signal);
                        return {
                            destination: Object.freeze({ ...destination, name }),
                            async approve(database, signal) {
                                const stage = reviewed;
                                if (!stage)
                                    throw new Error("Review the merge again before approving.");
                                reviewed = undefined;
                                try {
                                    await run(database, signal, async () => {
                                        if (readPending(key))
                                            throw new Error("Resolve the pending merge first.");
                                        await checkLocal?.();
                                        await requireLocal(database, local);
                                        await requireRemote(id, remote, signal);
                                        await requireLocal(database, local);
                                        const pending = {
                                            namespace,
                                            creationKey,
                                            clientId,
                                            loginState,
                                            id,
                                            operation: crypto.randomUUID(),
                                            local,
                                            remote,
                                            candidate,
                                            committed: false,
                                        };
                                        await retain(pending, stage, signal);
                                        await publish(database, pending, stage, false, signal);
                                    });
                                }
                                finally {
                                    stage.close();
                                }
                            },
                            decline() {
                                reviewed?.close();
                                reviewed = undefined;
                            },
                        };
                    }
                    catch (cause) {
                        reviewed?.close();
                        throw cause;
                    }
                });
            });
        },
        async retry(database, signal) {
            await run(database, signal, async () => {
                const pending = readPending(key);
                if (!pending || !owns(pending))
                    throw new Error("This sign-in cannot retry the pending merge.");
                await checkLocal?.();
                let committed = await checkReceipt(pending, signal);
                await requireLocal(database, pending.local, committed);
                if (!committed) {
                    try {
                        await requireRemote(pending.id, pending.remote, signal);
                    }
                    catch (cause) {
                        // An earlier compare can commit between the receipt check and the Pull.
                        if (!(cause instanceof SyncError && cause.code === "destination-changed") ||
                            !(await checkReceipt(pending, signal)))
                            throw cause;
                        committed = true;
                    }
                }
                const stage = await reopen(pending);
                try {
                    await publish(database, pending, stage, committed, signal);
                }
                finally {
                    stage.close();
                }
            });
        },
        async resolve(database, signal) {
            return run(database, signal, async () => {
                const pending = readPending(key);
                if (!pending || !matches(pending))
                    throw new Error("This account cannot resolve the pending merge.");
                const { client, attach } = connection(pending.id, true, signal);
                const committed = await client.resolvePublication({
                    ...attach,
                    publication: publication(pending),
                });
                requireActive(attach.signal);
                if (pending.committed && !committed)
                    throw new Error("The prior Storage receipt is no longer available. No history was sent.");
                // Keep the exact resolved tuple and its private candidate, but free the active slot.
                localStorage.setItem(candidateName(key, pending.operation), JSON.stringify({ ...pending, committed }));
                localStorage.removeItem(key);
                return committed;
            });
        },
    };
}
//# sourceMappingURL=sql-merge.js.map