import type {
  JsChangeEvent,
  KvChangeSubscription as WasmChangeSubscription,
} from "../pkg/ofdb_kv_wasm.js";
import { KvError, wrapError } from "./error.js";
import { Handle } from "./handle.js";

/** Observe local commit wakeups. Only one read or wait can run at a time. */
export class KvChangeSubscription {
  private readonly handle: Handle<WasmChangeSubscription>;
  private active = true;

  constructor(wasm: WasmChangeSubscription) {
    this.handle = new Handle(wasm, "change subscription is closed");
  }

  /** Cancel an idle wait and release this subscription after pending calls settle. */
  close(): void {
    this.active = false;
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
      return await this.handle.run((wasm) => wasm.waitForChanges(() => this.active), true);
    } catch (error) {
      throw wrapError(error, KvError);
    }
  }
}
