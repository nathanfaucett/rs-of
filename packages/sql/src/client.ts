import { DbError, SqlError, wrapError } from "./error.js";
import { Handle } from "./handle.js";
import { type Migration, MigrationError, type MigrationResult } from "./migration.js";
import type { QueryParams, Result } from "./result.js";
import { decodeResults, encodeParams } from "./result.js";
import { parseRows, type RowParser } from "./select.js";
import { Transaction } from "./transaction.js";
import type { WasmSqlClient } from "./wasm.js";

const MAX_CONFLICT_RETRIES = 16;

/** SQL query handle — the only API for SQL reads and writes. */
export class Client {
  private readonly handle: Handle<WasmSqlClient>;

  constructor(wasm: WasmSqlClient) {
    this.handle = new Handle(wasm);
  }

  /** Release this handle after in-flight calls settle. No new calls are allowed. */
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
      const raw = await this.handle.run((wasm) => wasm.execute(sql, encoded));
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
      const raw = await this.handle.run((wasm) => wasm.execute(sql, encoded));
      return decodeResults(raw);
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Apply the complete migration list. Each pending version commits with its history record. */
  async migrate(migrations: readonly Migration[]): Promise<MigrationResult> {
    try {
      const raw = await this.handle.run((wasm) => wasm.migrate(JSON.stringify(migrations)));
      return JSON.parse(raw) as MigrationResult;
    } catch (error) {
      if (
        error instanceof globalThis.Error &&
        "migration" in error &&
        typeof error.migration === "string"
      ) {
        throw new MigrationError(error as globalThis.Error & { migration: string });
      }
      throw wrapError(error, SqlError);
    }
  }

  /** Start a transaction that holds statements until commit or rollback. */
  async transaction(): Promise<Transaction> {
    try {
      const wasm = await this.handle.run((wasm) => wasm.transaction());
      return new Transaction(wasm);
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /**
   * Run `action` in a transaction and commit it. Another commit, such as a sync, can replace
   * the snapshot. Nothing is applied then, and `action` runs again in a fresh transaction.
   * Keep other side effects and slow work out of `action`.
   */
  async withTransaction<T>(action: (transaction: Transaction) => Promise<T>): Promise<T> {
    for (let retries = 0; ; retries++) {
      const transaction = await this.transaction();
      try {
        const result = await action(transaction);
        await transaction.commit();
        return result;
      } catch (error) {
        // A started commit has already consumed the transaction.
        await transaction.rollback().catch(() => {});
        const conflict = error instanceof DbError && error.kind === "conflict";
        if (!conflict || retries === MAX_CONFLICT_RETRIES) throw error;
      } finally {
        transaction.close();
      }
    }
  }

  /** Return a clone of this client with a request deadline in milliseconds. */
  withDeadline(ms: bigint): Client {
    if (typeof ms !== "bigint" || ms <= 0n || ms > 18446744073709551615n) {
      throw new SqlError("validation", "deadline must be a positive u64 bigint in milliseconds");
    }
    return new Client(this.handle.get().with_deadline(ms));
  }

  /** Return an independent clone sharing the same storage. */
  clone(): Client {
    return new Client(this.handle.get().clone_client());
  }
}
