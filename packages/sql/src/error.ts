const categories = {
  validation: true,
  rejected: true,
  unsupported: true,
  "limit-exceeded": true,
  conflict: true,
  storage: true,
  timeout: true,
  connect: true,
  transport: true,
  protocol: true,
  internal: true,
} as const;

export type DbErrorKind = keyof typeof categories | "query";

export function errorKind(error: unknown): DbErrorKind {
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

/** Base error for all @ofsdk/sql operations. */
export class DbError extends globalThis.Error {
  readonly kind: DbErrorKind;

  constructor(kind: DbErrorKind, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = "DbError";
    this.kind = kind;
  }
}

/** Error from a SQL store operation. */
export class SqlError extends DbError {
  constructor(kind: DbErrorKind, message: string, options?: ErrorOptions) {
    super(kind, message, options);
    this.name = "SqlError";
  }
}

/** A started commit failed. Its durable outcome must be checked by reopening and reading. */
export class CommitError extends SqlError {
  readonly outcome = "unknown";

  constructor(cause: unknown) {
    super(errorKind(cause), "SQL commit failed; durable outcome is unknown", {
      cause,
    });
    this.name = "CommitError";
  }
}

/** Wrap a raw WASM/JS error into a typed DbError subclass. */
export function wrapError(error: unknown, fallback: typeof SqlError = SqlError): DbError {
  if (error instanceof DbError) return error;
  const message =
    error instanceof globalThis.Error
      ? error.message
      : typeof error === "object" &&
          error !== null &&
          "message" in error &&
          typeof error.message === "string"
        ? error.message
        : String(error);
  return new fallback(errorKind(error), message, { cause: error });
}
