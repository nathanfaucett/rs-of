import { isBinding, nonempty, type Receipt } from "./sql-binding";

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

export const pendingKey = (databaseName: string) => `${databaseName}:storage-binding:pending-merge`;
const uuid = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i;
const hash = /^[\da-f]{64}$/;
export function readPending(key: string): Pending | undefined {
  const raw = localStorage.getItem(key);
  if (raw === null) return;
  try {
    const value = JSON.parse(raw);
    const parts: unknown = JSON.parse(value.namespace);
    if (
      Object.keys(value).length === 10 &&
      Array.isArray(parts) &&
      parts.length === 4 &&
      parts.every(nonempty) &&
      JSON.stringify(parts) === value.namespace &&
      [value.creationKey, value.clientId, value.loginState].every(nonempty) &&
      [value.id, value.operation].every((id) => typeof id === "string" && uuid.test(id)) &&
      [value.local, value.remote, value.candidate].every(
        (rev) => typeof rev === "string" && hash.test(rev)
      ) &&
      typeof value.committed === "boolean"
    )
      return value;
  } catch {
    // Invalid active metadata must never be treated as absence.
  }
  throw new Error("Invalid pending merge. Your data is still local.");
}

/** Blocks other initial operations, including when pending metadata is invalid. */
export function hasPendingSqlMerge(databaseName: string): boolean {
  return readPending(pendingKey(databaseName)) !== undefined;
}

export const uploadReceiptKey = (databaseName: string) =>
  `${databaseName}:storage-binding:upload-receipt`;
// A confirmed receipt that could not be written is shared by all SDK handles in this runtime.
export const memoryUploadReceipts = new Map<string, Receipt>();

export function readUploadReceipt(key: string): Receipt | undefined {
  try {
    const raw = localStorage.getItem(key);
    if (raw === null) return memoryUploadReceipts.get(key);
    const value: Receipt | null = JSON.parse(raw);
    if (
      value !== null &&
      Object.keys(value).length === 4 &&
      [value.loginState, value.clientId, value.creationKey].every(nonempty) &&
      isBinding(value.binding)
    )
      return value;
  } catch (cause) {
    throw new Error("Unreadable upload receipt. Your data was kept.", { cause });
  }
  throw new Error("Invalid upload receipt. Your data was kept.");
}

export function requireNoPendingMerge(databaseName: string) {
  if (hasPendingSqlMerge(databaseName)) throw new Error("Resolve the pending merge first.");
}

export function requireNoPendingUpload(databaseName: string) {
  if (readUploadReceipt(uploadReceiptKey(databaseName)))
    throw new Error("Resolve the pending upload first.");
}

export function requireNoPendingSqlOperation(databaseName: string, binding?: Receipt["binding"]) {
  const merge = readPending(pendingKey(databaseName));
  // A completed binding can survive a failed metadata cleanup. Only its exact receipt is inert.
  if (
    merge &&
    (!merge.committed ||
      merge.namespace !== binding?.namespace ||
      merge.id !== binding.id ||
      merge.operation !== binding.confirmationId)
  )
    throw new Error("Resolve the pending merge first.");
  const upload = readUploadReceipt(uploadReceiptKey(databaseName));
  if (
    upload &&
    (upload.binding.namespace !== binding?.namespace ||
      upload.binding.id !== binding.id ||
      upload.binding.confirmationId !== binding.confirmationId)
  )
    throw new Error("Resolve the pending upload first.");
}
