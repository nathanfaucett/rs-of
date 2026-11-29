export function sqlSyncNamespace({ issuer, storage, application, subject }) {
    return JSON.stringify([issuer, storage, application, subject]);
}
export function encodeSqlSyncBinding(binding) {
    return new TextEncoder().encode(JSON.stringify(binding));
}
export function nonempty(value) {
    return typeof value === "string" && value.length > 0;
}
export function isBinding(value) {
    if (typeof value !== "object" || value === null || Array.isArray(value))
        return false;
    const { namespace, id, confirmationId, verification } = value;
    if (Object.keys(value).length !== 4 ||
        !nonempty(namespace) ||
        typeof id !== "string" ||
        !/^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(id) ||
        !nonempty(confirmationId) ||
        !Array.isArray(verification) ||
        verification.length !== 0)
        return false;
    const parts = JSON.parse(namespace);
    return (Array.isArray(parts) &&
        parts.length === 4 &&
        parts.every(nonempty) &&
        JSON.stringify(parts) === namespace);
}
export class InvalidSqlSyncBindingError extends Error {
    constructor(options) {
        super("Invalid local Storage binding. Your data is still local.", options);
    }
}
export async function readSqlSyncBinding(database) {
    const tag = await database.initialRestoreTag();
    if (!tag)
        return undefined;
    try {
        const value = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(tag));
        if (isBinding(value))
            return { ...value, tag };
    }
    catch (cause) {
        throw new InvalidSqlSyncBindingError({ cause });
    }
    throw new InvalidSqlSyncBindingError();
}
//# sourceMappingURL=sql-binding.js.map