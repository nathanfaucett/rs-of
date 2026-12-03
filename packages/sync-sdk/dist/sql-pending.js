const nonempty = (value) => typeof value === "string" && value.length > 0;
export const pendingKey = (databaseName) => `${databaseName}:storage-binding:pending-merge`;
const uuid = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i;
const hash = /^[\da-f]{64}$/;
export function readPending(key) {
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
export function hasPendingSqlMerge(databaseName) {
    return readPending(pendingKey(databaseName)) !== undefined;
}
export function requireNoPendingMerge(databaseName) {
    if (hasPendingSqlMerge(databaseName))
        throw new Error("Resolve the pending merge first.");
}
export function requireNoPendingSqlOperation(databaseName) {
    if (hasPendingSqlMerge(databaseName))
        throw new Error("Resolve the pending merge first.");
}
//# sourceMappingURL=sql-pending.js.map