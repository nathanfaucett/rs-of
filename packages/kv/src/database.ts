import type {
  JsChangeEvent,
  KvChangeSubscription,
  KvSyncRole,
  KvSyncTransport,
} from "../pkg/ofdb_kv_wasm.js";
import { Client } from "./client.js";
import { KvError, wrapError } from "./error.js";
import { Handle } from "./handle.js";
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
    transport: KvSyncTransport,
    role: KvSyncRole,
    canSync: () => boolean
  ): Promise<void> {
    try {
      if (typeof canSync !== "function") {
        throw new KvError("internal", "canSync callback is required");
      }
      await this.handle.run((wasm) => wasm.synchronize_history(transport, role, canSync));
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Observe committed changes for caller-owned synchronization. */
  syncChanges(): KvChangeSubscription {
    try {
      return this.handle.get().sync_changes();
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }
}

export type { JsChangeEvent, KvChangeSubscription };
