export function listenForSqlWake(wake) {
    const document = globalThis.document;
    function onVisibilityChange() {
        if (document.visibilityState === "visible")
            wake();
    }
    globalThis.addEventListener?.("online", wake);
    globalThis.addEventListener?.("focus", wake);
    globalThis.addEventListener?.("pageshow", wake);
    document?.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
        globalThis.removeEventListener?.("online", wake);
        globalThis.removeEventListener?.("focus", wake);
        globalThis.removeEventListener?.("pageshow", wake);
        document?.removeEventListener("visibilitychange", onVisibilityChange);
    };
}
//# sourceMappingURL=sql-wake.js.map