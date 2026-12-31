import { CommitError, errorKind, SqlError, wrapError } from "./error.js";
import { Handle } from "./handle.js";
import { type MigrationFiles, type MigrationResult, runMigrations } from "./migration.js";
import type { QueryParams, Result } from "./result.js";
import { decodeResults, encodeParams } from "./result.js";
import { parseRows, type RowParser } from "./select.js";
import type { WasmSqlTransaction } from "./wasm.js";

/** SQL transaction — holds statements until commit or rollback. */
export class Transaction {
  private readonly handle: Handle<WasmSqlTransaction>;

  constructor(wasm: WasmSqlTransaction) {
    this.handle = new Handle(wasm);
  }

  /** Discard uncommitted work after any in-flight execution settles. */
  close(): void {
    this.handle.close();
  }

  /**
   * Execute SQL and parse the single statement result.
   * Works with SELECT, or INSERT/UPDATE/DELETE with RETURNING.
   * @param sql SQL text (one statement)
   * @param parser Synchronous row → T
   * @param params Optional positional/named parameters
   */
  async execute<T>(sql: string, parser: RowParser<T>, params?: QueryParams): Promise<T[]> {
    try {
      const encoded = encodeParams(params);
      const raw = await this.handle.run((wasm) => wasm.execute(sql, encoded), true);
      return parseRows(decodeResults(raw), parser);
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /**
   * Execute SQL and return raw results for all statements.
   * Use for multi-statement batches or when typed parsing is not needed.
   * @param sql SQL text (one or more statements)
   * @param params Optional positional/named parameters
   */
  async executeRaw(sql: string, params?: QueryParams): Promise<Result[]> {
    try {
      const encoded = encodeParams(params);
      const raw = await this.handle.run((wasm) => wasm.execute(sql, encoded), true);
      return decodeResults(raw);
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /**
   * Apply the complete set of SQL files in this transaction. Does not commit.
   * A `Plan` error changes nothing. After any other error, the transaction cannot commit.
   */
  async migrate(files: MigrationFiles): Promise<MigrationResult> {
    return runMigrations(files, (json) => this.handle.run((wasm) => wasm.migrate(json), true));
  }

  /**
   * Consumes the transaction. A `conflict` proves that nothing was applied. A `CommitError`
   * does not prove rollback: reopen and read.
   */
  async commit(): Promise<void> {
    const wasm = this.handle.take();
    try {
      await wasm.commit();
    } catch (error) {
      if (errorKind(error) === "conflict") throw wrapError(error, SqlError);
      throw new CommitError(error);
    }
  }

  /** Discard all pending statements. */
  async rollback(): Promise<void> {
    try {
      await this.handle.take().rollback();
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }
}
