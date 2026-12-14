import { KvError } from "./error.js";

/** Do not free a Rust handle while a generated async call still borrows it. */
export class Handle<T extends { free(): void }> {
  private value: T | undefined;
  private closed: boolean = false;
  private pending = 0;
  private readonly closedMessage: string;

  constructor(value: T, closedMessage = "KV handle is closed") {
    this.value = value;
    this.closedMessage = closedMessage;
  }

  get(): T {
    if (this.closed || !this.value) {
      throw new KvError("internal", this.closedMessage);
    }
    return this.value;
  }

  async run<R>(operation: (value: T) => Promise<R>, exclusive = false): Promise<R> {
    const value = this.get();
    if (exclusive && this.pending !== 0) {
      throw new KvError("internal", "transaction is busy");
    }
    this.pending++;
    try {
      return await operation(value);
    } finally {
      this.pending--;
      if (this.closed && this.pending === 0) this.release();
    }
  }

  close(): void {
    this.closed = true;
    if (this.pending === 0) this.release();
  }

  private release(): void {
    const value = this.value;
    this.value = undefined;
    value?.free();
  }
}
