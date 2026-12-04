import { type SqlSyncDestination, sqlSyncNamespace } from "./sql-binding";
import { publicationJournal } from "./sql-journal";

export type Pending = {
  namespace: string;
  creationKey: string;
  loginState: string;
  clientId: string;
  id: string;
  operation: string;
  local: string;
  remote: string;
  candidate: string;
  committed: boolean;
};

const nonempty = (value: unknown): value is string => typeof value === "string" && value.length > 0;

export const pendingKey = (
  databaseName: string,
  destination: SqlSyncDestination,
  creationKey: string
) =>
  `of:sql:publication:${JSON.stringify([databaseName, sqlSyncNamespace(destination), creationKey])}`;
const uuid = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i;
const hash = /^[\da-f]{64}$/;

function parsePending(raw: string): Pending {
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value !== "object" || value === null || Array.isArray(value)) throw new Error();
    const record = value as Partial<Pending>;
    if (typeof record.namespace !== "string") throw new Error();
    const parts: unknown = JSON.parse(record.namespace);
    if (
      Object.keys(record).length === 10 &&
      Array.isArray(parts) &&
      parts.length === 4 &&
      parts.every(nonempty) &&
      JSON.stringify(parts) === record.namespace &&
      [record.creationKey, record.clientId, record.loginState].every(nonempty) &&
      [record.id, record.operation].every((id) => typeof id === "string" && uuid.test(id)) &&
      [record.local, record.remote, record.candidate].every(
        (rev) => typeof rev === "string" && hash.test(rev)
      ) &&
      typeof record.committed === "boolean"
    )
      return record as Pending;
  } catch {
    // Invalid active metadata must never be treated as absence.
  }
  throw new Error("Invalid pending merge. Your data is still local.");
}

const samePublication = (left: Pending, right: Pending) =>
  left.namespace === right.namespace &&
  left.creationKey === right.creationKey &&
  left.loginState === right.loginState &&
  left.clientId === right.clientId &&
  left.id === right.id &&
  left.operation === right.operation &&
  left.local === right.local &&
  left.remote === right.remote &&
  left.candidate === right.candidate;

export async function readPending(name: string, key: string): Promise<Pending | undefined> {
  const journaled = await publicationJournal(name, "readonly", (store) => store.get(key));
  const raw = journaled ?? globalThis.localStorage?.getItem(key);
  return raw == null ? undefined : parsePending(raw);
}

export async function savePending(name: string, key: string, pending: Pending): Promise<void> {
  let failure: unknown;
  try {
    await publicationJournal(name, "readwrite", (store) => {
      const current = store.get(key);
      current.onsuccess = () => {
        try {
          const raw = current.result ?? globalThis.localStorage?.getItem(key);
          if (raw == null) {
            store.add(JSON.stringify(pending), key);
            return;
          }
          const previous = parsePending(raw);
          if (!samePublication(previous, pending)) {
            failure = new Error("Resolve the pending merge first.");
            current.transaction?.abort();
            return;
          }
          store.put(
            JSON.stringify({
              ...pending,
              committed: previous.committed || pending.committed,
            }),
            key
          );
        } catch (cause) {
          failure = cause;
          current.transaction?.abort();
        }
      };
      return current;
    });
  } catch (cause) {
    if (failure !== undefined) throw failure;
    if (cause instanceof DOMException && cause.name === "ConstraintError")
      throw new Error("Resolve the pending merge first.", { cause });
    throw cause;
  }
}

export async function removePending(name: string, key: string, operation: string): Promise<void> {
  const legacy = globalThis.localStorage?.getItem(key);
  if (legacy !== null && legacy !== undefined && parsePending(legacy).operation === operation)
    globalThis.localStorage?.removeItem(key);

  let failure: unknown;
  try {
    await publicationJournal(name, "readwrite", (store) => {
      const current = store.get(key);
      current.onsuccess = () => {
        if (current.result == null) return;
        try {
          if (parsePending(current.result).operation === operation) store.delete(key);
        } catch (cause) {
          failure = cause;
          current.transaction?.abort();
        }
      };
      return current;
    });
  } catch (cause) {
    if (failure !== undefined) throw failure;
    throw cause;
  }
}

export async function requireNoPendingMerge(name: string, key: string): Promise<void> {
  if (await readPending(name, key)) throw new Error("Resolve the pending merge first.");
}
