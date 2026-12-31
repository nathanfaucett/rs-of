import { type DbError, errorKind, SqlError, wrapError } from "./error.js";

/**
 * SQL text by path. The last path segment must be `<version>_<description>.sql`:
 * a positive `u32` version, then lowercase ASCII letters, digits, and underscores.
 * Files run in version order. Versions must be unique; gaps are permitted.
 */
export type MigrationFiles = Readonly<Record<string, string>>;

export interface MigrationResult {
  readonly currentVersion: number;
  readonly appliedVersions: number[];
}

export type MigrationPhase = "Plan" | "Begin" | "History" | "Execute" | "Record" | "Commit";

/** SQL and data are excluded from this error. Commit failure does not prove rollback. */
export class MigrationError extends SqlError {
  readonly version: number | undefined;
  readonly phase: MigrationPhase;
  readonly outcome: "unknown" | undefined;

  constructor(cause: globalThis.Error & { migration: string }) {
    const details = JSON.parse(cause.migration) as {
      version: number | null;
      phase: MigrationPhase;
      outcome: "unknown" | null;
    };
    super(errorKind(cause), cause.message, { cause });
    this.name = "MigrationError";
    this.version = details.version ?? undefined;
    this.phase = details.phase;
    this.outcome = details.outcome ?? undefined;
  }
}

export async function runMigrations(
  files: MigrationFiles,
  run: (files: string) => Promise<string>
): Promise<MigrationResult> {
  try {
    return JSON.parse(await run(JSON.stringify(files))) as MigrationResult;
  } catch (error) {
    throw wrapMigrationError(error);
  }
}

function wrapMigrationError(error: unknown): DbError {
  if (
    error instanceof globalThis.Error &&
    "migration" in error &&
    typeof error.migration === "string"
  ) {
    return new MigrationError(error as globalThis.Error & { migration: string });
  }
  return wrapError(error, SqlError);
}
