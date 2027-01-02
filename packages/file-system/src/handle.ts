import { failure } from "./error.js";

/** Releases a resource only after the calls that still use it settle. */
export class Handle<T> {
  private value: T | undefined;
  private closed: boolean = false;
  private pending = 0;
  private readonly release: (value: T) => void;
  private readonly closedMessage: string;

  constructor(value: T, release: (value: T) => void, closedMessage: string) {
    this.value = value;
    this.release = release;
    this.closedMessage = closedMessage;
  }

  get(): T {
    if (this.closed || this.value === undefined) throw failure("rejected", this.closedMessage);
    return this.value;
  }

  async run<R>(operation: (value: T) => Promise<R>, exclusive = false): Promise<R> {
    const value = this.get();
    if (exclusive && this.pending !== 0) throw failure("rejected", "handle is busy");
    this.pending++;
    try {
      return await operation(value);
    } finally {
      this.pending--;
      if (this.closed) this.settle();
    }
  }

  close(): void {
    this.closed = true;
    this.settle();
  }

  private settle(): void {
    if (this.pending !== 0 || this.value === undefined) return;
    const value = this.value;
    this.value = undefined;
    this.release(value);
  }
}
