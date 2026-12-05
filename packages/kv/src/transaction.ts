import type { Entry } from "./client.js";
import { KvError, wrapError } from "./error.js";
import type { DbValue } from "./value.js";
import type { WasmKvTransaction } from "./wasm.js";

/** KV transaction — holds operations until commit or rollback. */
export class Transaction {
  private wasm: WasmKvTransaction;

  constructor(wasm: WasmKvTransaction) {
    this.wasm = wasm;
  }

  async get<T extends DbValue = DbValue>(key: string): Promise<T | undefined> {
    try {
      const raw = await this.wasm.get(key);
      return (raw === undefined ? undefined : JSON.parse(raw)) as T | undefined;
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async set(key: string, value: DbValue, expiresAt?: number): Promise<void> {
    try {
      const encoded = JSON.stringify(value);
      if (expiresAt === undefined) await this.wasm.set(key, encoded);
      else await this.wasm.set_with_expiry(key, encoded, BigInt(expiresAt));
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async delete(key: string): Promise<void> {
    try {
      await this.wasm.delete(key);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async scan(start: string, end: string): Promise<Entry[]> {
    try {
      const raw = await this.wasm.scan(start, end);
      return JSON.parse(raw) as Entry[];
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async scanPrefix(prefix: string): Promise<Entry[]> {
    try {
      const raw = await this.wasm.scan_prefix(prefix);
      return JSON.parse(raw) as Entry[];
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async scanAll(): Promise<Entry[]> {
    try {
      const raw = await this.wasm.scan_all();
      return JSON.parse(raw) as Entry[];
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Commit all pending operations. */
  async commit(): Promise<void> {
    try {
      await this.wasm.commit();
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Discard all pending operations. */
  async rollback(): Promise<void> {
    try {
      await this.wasm.rollback();
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }
}
