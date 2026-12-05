import { Database, JsSqlSyncTransport } from "@ofsdk/sql";
import { openSyncRecoveryCandidate } from "@ofsdk/sql/internal";
import { SyncError } from "@ofsdk/storage-sync-client";
import { sqlSyncNamespace, } from "./sql-binding";
import { sqlSyncClient } from "./sql-error";
import { pendingKey, readPending, removePending, savePending } from "./sql-pending";
const candidateName = (key, operation) => `${key}:${operation}`;
const encode = (bytes) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
const decode = (value) => Uint8Array.from(value.match(/../g) ?? [], (byte) => Number.parseInt(byte, 16));
async function exchangeHistory(database, session, checkActive, send = (bytes) => session.send(bytes)) {
    try {
        await database.synchronizeHistory(new JsSqlSyncTransport({
            async send(bytes) {
                if (!checkActive())
                    throw new SyncError("cancelled", "Sign-in session ended");
                await send(bytes);
            },
            receive: () => session.receive(),
        }), undefined, () => !session.failure && checkActive());
    }
    catch (cause) {
        throw session.failure ?? cause;
    }
}
/** Capture one verified session and local database name without starting sync. */
export function createSqlMerge(context, storageAccess, { creationKey, databaseName, records, validate, }) {
    const { issuer, storage, application, subject, clientId, loginState, checkActive } = context;
    const destination = { issuer, storage, application, subject };
    const namespace = sqlSyncNamespace(destination);
    const key = pendingKey(databaseName, destination, creationKey);
    const matches = (pending) => pending.namespace === namespace && pending.creationKey === creationKey;
    const owns = (pending) => matches(pending) && pending.loginState === loginState && pending.clientId === clientId;
    const save = (pending) => savePending(databaseName, key, pending);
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
        requireActive(signal);
        return action(signal);
    }
    function connection(id, write, cancellation) {
        requireActive(cancellation);
        const timeout = AbortSignal.timeout(135_000);
        const signal = cancellation ? AbortSignal.any([cancellation, timeout]) : timeout;
        return {
            ...sqlSyncClient({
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
            const { client, attach, error } = connection(id, false, signal);
            const session = await client.attachRevisionedPull(attach).catch((cause) => {
                throw error(cause);
            });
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
        if (encode(await database.historyRevision()) === local)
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
        const saved = await openSyncRecoveryCandidate(name);
        let retained = false;
        try {
            await saved.publishLocalHistory(stage, await saved.historyRevision(), decode(pending.candidate), new TextEncoder().encode(pending.operation), () => active(signal));
            requireActive(signal);
            await save(pending);
            retained = true;
        }
        finally {
            saved.close();
            if (!retained)
                indexedDB.deleteDatabase(`ofdb:sql:${name}`);
        }
    }
    async function reopen(pending) {
        const saved = await openSyncRecoveryCandidate(candidateName(key, pending.operation));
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
    async function confirmReceipt(pending, signal) {
        if ((await find(signal))?.id !== pending.id)
            throw new Error("The remote Resource changed. The saved merge candidate was kept.");
        const { client, attach, error } = connection(pending.id, true, signal);
        const committed = await client
            .checkPublication({
            ...attach,
            publication: publication(pending),
        })
            .catch((cause) => {
            throw error(cause);
        });
        requireActive(attach.signal);
        if (!committed)
            throw new Error("Storage did not confirm the exact merge receipt. The candidate was kept. Sync to this destination is blocked until Storage confirms the receipt.");
        await save({ ...pending, committed: pending.committed || committed });
    }
    async function publishRemote(pending, stage, database, signal) {
        const { client, attach, error } = connection(pending.id, true, signal);
        const session = await client
            .attachComparePublish({
            ...attach,
            publication: publication(pending),
        })
            .catch((cause) => {
            throw error(cause);
        });
        try {
            const sendReviewed = await database.fenceHistorySends(() => requireLocal(database, pending.local));
            await exchangeHistory(stage, session, attach.checkActive, (bytes) => sendReviewed(() => {
                requireActive(attach.signal);
                session.send(bytes);
            }));
            await session.waitForPublish();
            requireActive(attach.signal);
            await save({ ...pending, committed: true });
        }
        finally {
            session.close();
        }
    }
    async function publishLocal(database, pending, stage, signal) {
        if (encode(await database.historyRevision()) !== pending.candidate) {
            await requireLocal(database, pending.local, true);
            requireActive(signal);
            try {
                await database.publishLocalHistory(stage, decode(pending.local), decode(pending.candidate), undefined, () => active(signal));
            }
            catch (cause) {
                requireActive(signal);
                await requireLocal(database, pending.local, true);
                throw new Error("Storage committed the merge, but the local merge was not saved. Retry the pending merge.", { cause });
            }
        }
        requireActive(signal);
        await removePending(databaseName, key, pending.operation);
        indexedDB.deleteDatabase(`ofdb:sql:${candidateName(key, pending.operation)}`);
    }
    return {
        async pending() {
            const pending = await readPending(databaseName, key);
            if (!pending)
                return;
            return {
                status: "pending-merge",
                committed: pending.committed,
                canRetry: owns(pending),
            };
        },
        async review(database, signal) {
            return run(database, signal, async (signal) => {
                if (await readPending(databaseName, key))
                    throw new Error("Resolve the pending merge first.");
                const resource = await find(signal);
                if (!resource)
                    return;
                const { id, name } = resource;
                if (await database.initialRestoreIsEligible())
                    throw new Error("Restore the remote database before starting a merge.");
                const local = encode(await database.historyRevision());
                return pull(id, signal, async (snapshot, remote) => {
                    if (await snapshot.initialRestoreIsEligible())
                        return undefined;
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
                                    await run(database, signal, async (signal) => {
                                        if (await readPending(databaseName, key))
                                            throw new Error("Resolve the pending merge first.");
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
                                        await requireLocal(database, pending.local);
                                        await publishRemote(pending, stage, database, signal);
                                        await publishLocal(database, pending, stage, signal);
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
            await run(database, signal, async (signal) => {
                const pending = await readPending(databaseName, key);
                if (!pending || !owns(pending))
                    throw new Error("This sign-in cannot retry the pending merge.");
                await confirmReceipt(pending, signal);
                const stage = await reopen(pending);
                try {
                    await publishLocal(database, pending, stage, signal);
                }
                finally {
                    stage.close();
                }
            });
        },
    };
}
//# sourceMappingURL=sql-merge.js.map