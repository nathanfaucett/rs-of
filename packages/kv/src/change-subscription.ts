import type {
  JsChangeEvent,
  KvSyncWork,
  KvChangeSubscription as WasmChangeSubscription,
} from "../pkg/ofdb_kv_wasm.js";
import { KvError, wrapError } from "./error.js";
import { Handle } from "./handle.js";

/** Observe local commit wakeups. Only one read or wait can run at a time. */
export class KvChangeSubscription {
  private readonly handle: Handle<WasmChangeSubscription>;
  private cancelWait: (() => void) | undefined;

  constructor(wasm: WasmChangeSubscription) {
    this.handle = new Handle(wasm, "change subscription is closed");
  }

  /** Cancel an idle wait and release this subscription after pending calls settle. */
  close(): void {
    this.cancelWait?.();
    this.handle.close();
  }

  /** Read the next wakeup. Reread the key through a Client and free the event. */
  async nextEvent(): Promise<JsChangeEvent | undefined> {
    try {
      return await this.handle.run((wasm) => wasm.nextEvent(), true);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Wait for an event, or return false if the subscription closes. */
  async waitForChanges(): Promise<boolean> {
    try {
      return await this.handle.run(async (wasm) => {
        const cancel = new Promise<void>((resolve) => {
          this.cancelWait = resolve;
        });
        try {
          return await wasm.waitForChanges(cancel);
        } finally {
          this.cancelWait = undefined;
        }
      }, true);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Capture one peer's pending work. Pass true to request a full comparison. */
  async pending(all = false): Promise<KvSyncWork> {
    try {
      return await this.handle.run((wasm) => wasm.pending(all), true);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }

  /** Acknowledge work after its selected exchange succeeds. */
  acknowledge(work: KvSyncWork): boolean {
    try {
      return this.handle.get().acknowledge(work);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }
}
