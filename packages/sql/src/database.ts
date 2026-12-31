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
import { deleteDatabase, listDatabases } from "./stored-databases.js";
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
  private readonly commitListeners = new Map<() => void, () => Promise<void>>();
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

  /** Names of the databases stored on this origin, including those of other apps. */
  static list(): Promise<string[]> {
    return listDatabases();
  }

  /**
   * Delete a stored database and its synchronization state. Close its handles in every tab
   * first, because they stop working. Rejects while the outcome of a publication is unknown.
   */
  static async delete(name: string): Promise<void> {
    assertDatabaseName(name);
    try {
      await deleteDatabase(name);
    } catch (error) {
      throw wrapError(error, SqlError);
    }
  }

  /** The local storage name, or undefined for a disposable database. */
  get storageName(): string | undefined {
    return this.name;
  }

  /** Release this handle. Independently owned clients remain usable. */
  close(): void {
    for (const stop of this.commitListeners.keys()) stop();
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
   * Observe coalesced changes in this IndexedDB store. Read current data in the
   * listener. Subscribe before the first read. No past commits are replayed.
   * Unsubscribe explicitly or close the database to stop watching.
   */
  onCommit(listener: () => void): () => void {
    return this.watchCommits(listener, false);
  }

  /**
   * Like {@link onCommit}, but only for writes made by a client of this store. Rows applied
   * from a replica do not notify, so a sync loop does not send them back.
   */
  onLocalCommit(listener: () => void): () => void {
    return this.watchCommits(listener, true);
  }

  private watchCommits(listener: () => void, localOnly: boolean): () => void {
    let active = true;
    let dirty = false;
    let pending: Promise<void> | undefined;
    let revision: bigint | undefined;
    const readChanges = async () => {
      while (dirty && active) {
        dirty = false;
        const current = await this.handle.run((wasm) => wasm.commit_revision(localOnly));
        const changed = revision !== undefined && revision !== current;
        revision = current;
        if (active && changed) listener();
      }
    };
    const check = () => {
      if (!active) return Promise.resolve();
      dirty = true;
      pending ??= readChanges().finally(() => {
        pending = undefined;
      });
      return pending;
    };
    const wake = () => void check().catch(() => {});
    const watch = this.handle.get().watch_commits(wake);
    let channel: BroadcastChannel | undefined;
    try {
      channel = new BroadcastChannel(`ofdb:sql:${this.name}`);
      channel.onmessage = wake;
    } catch {
      // Local commits and resume checks still work without BroadcastChannel.
    }
    const resume = () => {
      if (globalThis.document?.visibilityState !== "hidden") wake();
    };
    globalThis.addEventListener?.("focus", resume);
    globalThis.addEventListener?.("pageshow", resume);
    globalThis.document?.addEventListener("visibilitychange", resume);
    const stop = () => {
      if (!active) return;
      active = false;
      channel?.close();
      watch.free();
      globalThis.removeEventListener?.("focus", resume);
      globalThis.removeEventListener?.("pageshow", resume);
      globalThis.document?.removeEventListener("visibilitychange", resume);
      this.commitListeners.delete(stop);
    };
    this.commitListeners.set(stop, check);
    wake();
    return stop;
  }

  /** Check active subscriptions after a host-specific wakeup, such as an extension message. */
  async checkForCommits(): Promise<void> {
    await Promise.all(Array.from(this.commitListeners.values(), (check) => check()));
  }

  /** Reconcile a validated replica over one admitted, ordered connection. */
  syncDirectReplica(
    connection: DirectReplicaConnection,
    options: DirectReplicaOptions
  ): Promise<void> {
    return directReplica(this, connection, options, {
      serve: (transport, peer, agreed) =>
        this.withSyncTransport(transport, (wasm, frames, active) =>
          wasm.serve_replica_snapshot(frames, peer, agreed, active)
        ),
      receive: (transport, peer, tuple) =>
        this.withSyncTransport(transport, (wasm, frames, active) =>
          wasm.receive_replica(
            frames,
            peer,
            tuple,
            historyPolicy(options.records),
            active,
            Database.withStage((stage) => options.validate(stage))
          )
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
      migrate = async () => {},
      validate,
      directPeer = false,
    }: {
      scope: string;
      login: string;
      established: string | undefined;
      /** The peer is not Storage, so received rows count as local commits to upload. */
      directPeer?: boolean;
      records: readonly HistoryRecord[];
      /**
       * Upgrades a private copy of the peer's history when its schema differs. Run the
       * application's migrations on it. The exchange publishes the result to the peer.
       */
      migrate?(remote: Database): Promise<unknown>;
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
        directPeer,
        Database.withStage(migrate),
        Database.withStage(validate)
      )
    );
  }

  /**
   * Exchange SQL history v10 over caller-supplied byte frames.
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

  private static withStage(callback: (stage: Database) => Promise<unknown>) {
    return async (handle: WasmSqlDatabase) => {
      const stage = new Database(handle);
      try {
        await callback(stage);
      } finally {
        stage.close();
      }
    };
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
