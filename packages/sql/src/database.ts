import {
  JsSqlSyncTransport,
  type SqlHistoryResult,
  SqlHistoryRole,
  type SqlReplicaPeer,
} from "../pkg/ofdb_sql_wasm.js";
import { Client } from "./client.js";
import {
  type DirectReplicaConnection,
  type DirectReplicaOptions,
  directReplica,
} from "./direct-replica.js";
import { SqlError, wrapError } from "./error.js";
import { Handle } from "./handle.js";
import { matchesSchema } from "./schema.js";
import type { SyncRole, SyncTransport } from "./sync.js";
import type { Transaction } from "./transaction.js";
import type { WasmSqlDatabase } from "./wasm.js";
import { loadWasm } from "./wasm.js";

const databaseSlug = /^[A-Za-z0-9](?:[A-Za-z0-9._~-]*[A-Za-z0-9])?$/;

function requireActivity(canApply: () => boolean): () => boolean {
  if (typeof canApply !== "function") {
    throw new SqlError("internal", "canApply callback is required");
  }
  return canApply;
}

function assertDatabaseName(name: string): void {
  if (typeof name === "string" && databaseSlug.test(name)) return;
  throw new TypeError("Database name must be a non-empty URI-safe ASCII slug.");
}

/** Record policy for a private initial-history stage. */
export interface HistoryRecord {
  readonly table: string;
  readonly identity: string;
  /** Additional non-null fields that never change, such as the Vault ID on an item. */
  readonly stable?: readonly string[];
  /** Fields that must come from one live source together. */
  readonly envelope: readonly string[];
  /** Co-written fields. The first selects the unique source with the canonical value. */
  readonly resolveBy?: readonly string[];
}

/** Embedded SQL database handle. Opens the store and creates query handles. */
export class Database {
  private readonly handle: Handle<WasmSqlDatabase>;
  private readonly name: string | undefined;

  private constructor(wasm: WasmSqlDatabase, name?: string) {
    this.handle = new Handle(wasm);
    this.name = name;
  }

  /** Open a persistent SQL database backed by IndexedDB. */
  static async open(name: string): Promise<Database> {
    assertDatabaseName(name);
    try {
      const { SqlDatabase: WasmSqlDatabase } = await loadWasm();
      return new Database(await WasmSqlDatabase.open(name), name);
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Open a disposable database with no persistent replica identity. */
  static async inMemory(): Promise<Database> {
    const { SqlDatabase: WasmSqlDatabase } = await loadWasm();
    return new Database(WasmSqlDatabase.in_memory());
  }

  /** The local storage name, or undefined for a disposable database. */
  get storageName(): string | undefined {
    return this.name;
  }

  /** Release this handle. Independently owned clients remain usable. */
  close(): void {
    this.handle.close();
  }

  /** Create a query handle sharing this database's storage. */
  client(): Client {
    return new Client(this.handle.get().client());
  }

  /** Check whether this database has the complete table and index schema in `sql`. */
  async matchesSchema(sql: string): Promise<boolean> {
    const expected = await Database.inMemory();
    const actualClient = this.client();
    const expectedClient = expected.client();
    try {
      await expectedClient.executeRaw(sql);
      return await matchesSchema(actualClient, expectedClient);
    } catch (error) {
      throw wrapError(error, SqlError);
    } finally {
      actualClient.close();
      expectedClient.close();
      expected.close();
    }
  }

  /** Return false for a pristine store; reject retained stores with a different schema. */
  async isSchemaInitialized(sql: string): Promise<boolean> {
    if (await this.initialRestoreIsEligible()) return false;
    if (!(await this.matchesSchema(sql))) {
      throw new SqlError(
        "unsupported",
        "Database has retained history with an unsupported schema."
      );
    }
    return true;
  }

  /** Run a transaction with `sql` applied first only when the database is pristine. */
  async withSchemaTransaction<T>(
    sql: string,
    action: (transaction: Transaction) => Promise<T>
  ): Promise<T> {
    const initialized = await this.isSchemaInitialized(sql);
    const client = this.client();
    let transaction: Transaction | undefined;
    try {
      transaction = await client.transaction();
      if (!initialized) await transaction.executeRaw(sql);
      const result = await action(transaction);
      await transaction.commit();
      return result;
    } catch (error) {
      if (transaction) {
        try {
          await transaction.rollback();
        } catch {
          // Commit may have consumed the transaction before reporting its outcome.
        }
      }
      throw wrapError(error, SqlError);
    } finally {
      transaction?.close();
      client.close();
    }
  }

  /**
   * Observe coalesced durable changes to this IndexedDB store in the current WASM runtime.
   * Includes incoming history applied locally, not remote-only changes or writes in other tabs.
   * Returns a function to unsubscribe. No events are replayed at subscription time.
   */
  onCommit(listener: () => void): () => void {
    let subscribed = true;
    const watch = this.handle.get().watch_commits(() => {
      if (subscribed) listener();
    });
    return () => {
      if (!subscribed) return;
      subscribed = false;
      watch.free();
    };
  }

  /** Reconcile a validated replica over one admitted, ordered connection. */
  syncDirectReplica(
    connection: DirectReplicaConnection,
    options: DirectReplicaOptions
  ): Promise<void> {
    return directReplica(this, connection, options, {
      pin: () => this.handle.run(async (wasm) => new Database(await wasm.pin_replica_history())),
      empty: Database.inMemory,
      publish: (stage, tuple, active) =>
        this.handle.run((wasm) =>
          stage.handle.run((source) => wasm.publish_replica_stage(source, tuple, active))
        ),
      resolve: (tuple, active) =>
        this.handle.run((wasm) => wasm.resolve_replica_publication(tuple, active)),
    });
  }

  /** Reconcile one authorized replica. The caller supplies transport and wakeups. */
  syncReplica(
    peer: SqlReplicaPeer,
    {
      scope,
      login,
      established,
      records,
      validate,
    }: {
      scope: string;
      login: string;
      established: string | undefined;
      records: readonly HistoryRecord[];
      validate(stage: Database): Promise<unknown>;
    }
  ): Promise<string | undefined> {
    return this.handle.run((wasm) =>
      wasm.sync_replica(
        peer,
        scope,
        login,
        established,
        historyPolicy(records),
        async (handle: WasmSqlDatabase) => {
          const stage = new Database(handle);
          try {
            await validate(stage);
          } finally {
            stage.close();
          }
        }
      )
    );
  }

  /**
   * Exchange SQL history v7 over caller-supplied byte frames.
   * Transports must bound reads and queued frames before buffering.
   * The required synchronous `canApply` must return true before each local batch
   * and its commit. A commit already issued to IndexedDB can finish.
   */
  async synchronizeHistory(
    transport: SyncTransport,
    role: SyncRole = "initiator"
  ): Promise<SqlHistoryResult> {
    if (role !== "initiator" && role !== "responder") {
      throw new SqlError("rejected", "Invalid sync role");
    }
    const wasmRole = role === "initiator" ? SqlHistoryRole.Initiator : SqlHistoryRole.Responder;
    return this.withSyncTransport(transport, (wasm, frames, canApply) =>
      wasm.synchronize_history(frames, wasmRole, canApply)
    );
  }

  /** Reconcile two snapshots in a disposable in-memory database. Does not write either source. */
  async stageHistory(other: Database, records: readonly HistoryRecord[]): Promise<Database> {
    try {
      return await this.handle.run((left) =>
        other.handle.run(
          async (right) => new Database(await left.stage_history(right, historyPolicy(records)))
        )
      );
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Capture one bounded history revision, including retained tombstones. */
  async historyRevision(): Promise<Uint8Array> {
    try {
      return await this.handle.run((wasm) => wasm.history_revision());
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Check a history snapshot, then fence synchronous sends against later IndexedDB commits. */
  async fenceHistorySends(checkHistory: () => Promise<void>) {
    const revision = await this.handle.run((wasm) =>
      wasm.inspect_commit_revision((current: string) => current)
    );
    await checkHistory();
    return async (send: () => void): Promise<void> => {
      await this.handle.run((wasm) =>
        wasm.inspect_commit_revision((current: string) => {
          if (current !== revision)
            throw new SqlError("internal", "Local history changed before it could be sent.");
          send();
        })
      );
    };
  }

  /** Apply the exact private candidate and optionally save a replica tag in one local commit. */
  async publishLocalHistory(
    staged: Database,
    expected: Uint8Array,
    candidate: Uint8Array,
    tag: Uint8Array | undefined,
    canApply: () => boolean
  ): Promise<void> {
    try {
      const activity = requireActivity(canApply);
      return await this.handle.run((wasm) =>
        staged.handle.run((stage) =>
          wasm.publish_local_history(stage, expected, candidate, tag, activity)
        )
      );
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Preflight only. The restore transaction rechecks retained history. */
  async initialRestoreIsEligible(): Promise<boolean> {
    try {
      return await this.handle.run((wasm) => wasm.initial_restore_is_eligible());
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  async initialRestoreTag(): Promise<Uint8Array | undefined> {
    try {
      return await this.handle.run((wasm) => wasm.initial_restore_tag());
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Replace a matching local-only tag. The required `canApply` must allow the commit. */
  async replaceInitialRestoreTag(
    expected: Uint8Array | undefined,
    tag: Uint8Array,
    canApply: () => boolean
  ): Promise<boolean> {
    try {
      const activity = requireActivity(canApply);
      return await this.handle.run((wasm) =>
        wasm.replace_initial_restore_tag(expected, tag, activity)
      );
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** Receive into a transient stage and publish only into a pristine database. */
  async restoreHistory(
    transport: SyncTransport,
    signal: AbortSignal,
    tag: Uint8Array
  ): Promise<void> {
    return this.withSyncTransport(transport, (wasm, frames, canApply) =>
      wasm.restore_history(frames, signal, tag, canApply)
    );
  }

  private async withSyncTransport<T>(
    transport: SyncTransport,
    operation: (
      wasm: WasmSqlDatabase,
      frames: JsSqlSyncTransport,
      canApply: () => boolean
    ) => Promise<T>
  ): Promise<T> {
    try {
      requireActivity(transport.canApply);
      const canApply = () => transport.canApply();
      if (canApply() !== true) throw new SqlError("rejected", "local history apply cancelled");
      return await this.handle.run(async (wasm) => {
        const frames = new JsSqlSyncTransport(transport);
        try {
          return await operation(wasm, frames, canApply);
        } finally {
          frames.free();
        }
      });
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }
}

function historyPolicy(records: readonly HistoryRecord[]): string {
  return JSON.stringify(
    records.map(({ table, identity, stable, envelope, resolveBy }) => [
      table,
      identity,
      stable ?? [],
      envelope,
      resolveBy ?? [],
    ])
  );
}
