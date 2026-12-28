const categories = {
  validation: true,
  rejected: true,
  unsupported: true,
  "limit-exceeded": true,
  storage: true,
  timeout: true,
  connect: true,
  transport: true,
  protocol: true,
  internal: true,
} as const;

export type DbErrorKind = keyof typeof categories;

function errorKind(error: unknown): DbErrorKind {
  if (
    typeof error === "object" &&
    error !== null &&
    "kind" in error &&
    typeof error.kind === "string" &&
    Object.hasOwn(categories, error.kind)
  ) {
    return error.kind as DbErrorKind;
  }
  return "internal";
}

/** Base error for all @ofsdk/kv operations. */
export class DbError extends globalThis.Error {
  readonly kind: DbErrorKind;

  constructor(kind: DbErrorKind, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "DbError";
    this.kind = kind;
  }
}

/** Error from a KV store operation. */
export class KvError extends DbError {
  constructor(kind: DbErrorKind, message: string, options?: ErrorOptions) {
    super(kind, message, options);
    this.name = "KvError";
  }
}

/** A commit deadline expired before the durable outcome was known. */
export class CommitError extends KvError {
  readonly outcome = "unknown" as const;

  constructor(cause: DbError) {
    super(cause.kind, cause.message, { cause });
    this.name = "CommitError";
  }
}

/** Wrap a raw WASM/JS error into a typed DbError subclass. */
export function wrapError(error: unknown, fallback: typeof KvError): DbError {
  if (error instanceof DbError) return error;
  const message = error instanceof globalThis.Error ? error.message : String(error);
  return new fallback(errorKind(error), message, { cause: error });
}
