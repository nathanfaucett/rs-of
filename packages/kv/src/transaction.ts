import type { Entry } from "./client.js";
import { CommitError, KvError, wrapError } from "./error.js";
import { Handle } from "./handle.js";
import { expiryMillis, type KvValue } from "./value.js";
import type { WasmKvTransaction } from "./wasm.js";

/** KV transaction — holds operations until commit or rollback. */
export class Transaction {
  private readonly handle: Handle<WasmKvTransaction>;

  constructor(wasm: WasmKvTransaction) {
    this.handle = new Handle(wasm, "transaction is closed");
  }

  /** Discard uncommitted work after pending calls settle. */
  close(): void {
    this.handle.close();
  }

  async get<T extends KvValue = KvValue>(key: string): Promise<T | undefined> {
    try {
      const raw = await this.handle.run((wasm) => wasm.get(key), true);
      return (raw === undefined ? undefined : JSON.parse(raw)) as T | undefined;
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async set(key: string, value: KvValue, expiresAt?: number): Promise<void> {
    try {
      const encoded = JSON.stringify(value);
      if (expiresAt === undefined) await this.handle.run((wasm) => wasm.set(key, encoded), true);
      else
        await this.handle.run(
          (wasm) => wasm.set_with_expiry(key, encoded, expiryMillis(expiresAt)),
          true
        );
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async delete(key: string): Promise<void> {
    try {
      await this.handle.run((wasm) => wasm.delete(key), true);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async scan(start: string, end: string): Promise<Entry[]> {
    try {
      const raw = await this.handle.run((wasm) => wasm.scan(start, end), true);
      return JSON.parse(raw) as Entry[];
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async scanPrefix(prefix: string): Promise<Entry[]> {
    try {
      const raw = await this.handle.run((wasm) => wasm.scan_prefix(prefix), true);
      return JSON.parse(raw) as Entry[];
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  async scanAll(): Promise<Entry[]> {
    try {
      const raw = await this.handle.run((wasm) => wasm.scan_all(), true);
      return JSON.parse(raw) as Entry[];
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Commit pending operations and consume this transaction once admitted. */
  async commit(): Promise<void> {
    let issued = false;
    try {
      await this.handle.run((wasm) => {
        issued = true;
        this.close();
        return wasm.commit();
      }, true);
    } catch (error) {
      const failure = wrapError(error, KvError);
      throw issued && failure.kind === "timeout" ? new CommitError(failure) : failure;
    }
  }

  /** Discard pending operations and consume this transaction. */
  async rollback(): Promise<void> {
    try {
      await this.handle.run((wasm) => {
        this.close();
        return wasm.rollback();
      }, true);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }
}
