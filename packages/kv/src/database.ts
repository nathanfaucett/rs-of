import { KvSyncRole, type KvSyncWork } from "../pkg/ofdb_kv_wasm.js";
import { KvChangeSubscription } from "./change-subscription.js";
import { Client } from "./client.js";
import { KvError, wrapError } from "./error.js";
import { Handle } from "./handle.js";
import type { SyncRole, SyncTransport } from "./sync.js";
import type { WasmKvDatabase } from "./wasm.js";
import { loadWasm } from "./wasm.js";

/** Embedded KV database handle. Opens the store and creates query handles. */
export class Database {
  private readonly handle: Handle<WasmKvDatabase>;

  private constructor(wasm: WasmKvDatabase) {
    this.handle = new Handle(wasm);
  }

  /** Close this handle after pending calls settle. */
  close(): void {
    this.handle.close();
  }

  /** Open a persistent KV database backed by IndexedDB. */
  static async open(name: string): Promise<Database> {
    try {
      const { KvDatabase: WasmKvDatabase } = await loadWasm();
      const wasm = await WasmKvDatabase.open(name);
      return new Database(wasm);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Create a query handle sharing this database's storage. */
  client(): Client {
    return new Client(this.handle.get().client());
  }

  /** Exchange KV history with one authorized peer. The caller owns the connection. */
  async synchronizeHistory(
    transport: SyncTransport,
    role: SyncRole,
    work?: KvSyncWork
  ): Promise<void> {
    try {
      if (typeof transport.canApply !== "function") {
        throw new KvError("internal", "canApply callback is required");
      }
      if (role !== "initiator" && role !== "responder") {
        throw new KvError("rejected", "Invalid sync role");
      }
      const wasmRole = role === "initiator" ? KvSyncRole.Initiator : KvSyncRole.Responder;
      const canApply = () => transport.canApply();
      await this.handle.run((wasm) =>
        work
          ? wasm.synchronize_history_selected(transport, wasmRole, canApply, work)
          : wasm.synchronize_history(transport, wasmRole, canApply)
      );
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Observe committed changes for caller-owned synchronization. */
  syncChanges(): KvChangeSubscription {
    try {
      return new KvChangeSubscription(this.handle.get().sync_changes());
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }
}
