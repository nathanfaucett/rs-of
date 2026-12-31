export type {
  KvClient as WasmKvClient,
  KvDatabase as WasmKvDatabase,
  KvTransaction as WasmKvTransaction,
} from "../pkg/ofdb_kv_wasm.js";

let wasmModule: Promise<typeof import("../pkg/ofdb_kv_wasm.js")> | undefined;

/** Load and initialize the WASM module once per realm. Failed loads can be retried. */
export function loadWasm(): Promise<typeof import("../pkg/ofdb_kv_wasm.js")> {
  wasmModule ??= import("../pkg/ofdb_kv_wasm.js")
    .then(async (module) => {
      await module.default();
      return module;
    })
    .catch((error: unknown) => {
      wasmModule = undefined;
      throw error;
    });
  return wasmModule;
}
