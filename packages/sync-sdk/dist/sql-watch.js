import { sqlSyncError, wasCancelled } from "./sql-error";
import { createSqlNamedSync, } from "./sql-established-sync";
import { listenForSqlWake } from "./sql-wake";
/** Watch a named database for one verified session without taking ownership of the database. */
export function watchSqlNamedSync(database, context, storage, { signal, onStatus, onLocalChange, ...options }) {
    const controller = new AbortController();
    const active = () => !controller.signal.aborted && context.checkActive();
    let sync;
    let running;
    let pending = false;
    function report(state) {
        if (active())
            onStatus?.(state);
    }
    async function connect() {
        try {
            while (pending && !sync && active()) {
                pending = false;
                try {
                    report({ status: "connecting" });
                    ({ sync } = await createSqlNamedSync(database, context, storage, {
                        ...options,
                        signal: controller.signal,
                        onStatus: report,
                    }));
                    if (!sync && !pending)
                        report({ status: "idle" });
                }
                catch (cause) {
                    if (!wasCancelled(cause))
                        report({ status: "error", error: sqlSyncError(cause) });
                }
            }
        }
        finally {
            running = undefined;
        }
    }
    function wake() {
        // Once attached, the Resource lifecycle handles commit and browser wake-ups.
        if (sync || !active())
            return;
        pending = true;
        running ??= Promise.resolve().then(connect);
    }
    if (signal?.aborted)
        return { close: async () => { } };
    const unsubscribe = database.onCommit(() => {
        wake();
        if (active())
            onLocalChange?.();
    });
    const unlisten = listenForSqlWake(wake);
    signal?.addEventListener("abort", cancel, { once: true });
    wake();
    function cancel() {
        void close();
    }
    async function close() {
        if (!controller.signal.aborted) {
            controller.abort();
            unsubscribe();
            unlisten();
            signal?.removeEventListener("abort", cancel);
        }
        await running?.catch(() => { });
        await sync?.close();
    }
    return { close };
}
//# sourceMappingURL=sql-watch.js.map