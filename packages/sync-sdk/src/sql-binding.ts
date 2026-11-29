import type { Database } from "@ofsdk/sql";

export type SqlSyncDestination = {
  issuer: string;
  storage: string;
  application: string;
  subject: string;
};

export type VerifiedSqlSyncContext = SqlSyncDestination & {
  clientId: string;
  loginState: string;
  checkActive: () => boolean;
};

type Binding = {
  namespace: string;
  id: string;
  confirmationId: string;
  // Retain the exact current tag format without accepting upgrade state.
  verification: [];
};

export type Receipt = {
  binding: Binding;
  loginState: string;
  clientId: string;
  creationKey: string;
};

export function sqlSyncNamespace({ issuer, storage, application, subject }: SqlSyncDestination) {
  return JSON.stringify([issuer, storage, application, subject]);
}

export function encodeSqlSyncBinding(binding: Binding): Uint8Array {
  return new TextEncoder().encode(JSON.stringify(binding));
}

export function nonempty(value: unknown): value is string {
  return typeof value === "string" && value.length > 0;
}

export function isBinding(value: unknown): value is Binding {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const { namespace, id, confirmationId, verification } = value as Partial<Binding>;
  if (
    Object.keys(value).length !== 4 ||
    !nonempty(namespace) ||
    typeof id !== "string" ||
    !/^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(id) ||
    !nonempty(confirmationId) ||
    !Array.isArray(verification) ||
    verification.length !== 0
  )
    return false;
  const parts: unknown = JSON.parse(namespace);
  return (
    Array.isArray(parts) &&
    parts.length === 4 &&
    parts.every(nonempty) &&
    JSON.stringify(parts) === namespace
  );
}

export class InvalidSqlSyncBindingError extends Error {
  constructor(options?: ErrorOptions) {
    super("Invalid local Storage binding. Your data is still local.", options);
  }
}

export async function readSqlSyncBinding(database: Database) {
  const tag = await database.initialRestoreTag();
  if (!tag) return undefined;
  try {
    const value: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(tag));
    if (isBinding(value)) return { ...value, tag };
  } catch (cause) {
    throw new InvalidSqlSyncBindingError({ cause });
  }
  throw new InvalidSqlSyncBindingError();
}
