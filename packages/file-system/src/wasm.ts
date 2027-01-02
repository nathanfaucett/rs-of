type Wasm = typeof import("../pkg/file_system_wasm.js");

let wasmModule: Promise<Wasm> | undefined;

export async function loadWasm(): Promise<Wasm> {
  wasmModule ??= import("../pkg/file_system_wasm.js").then(async (module) => {
    await module.default();
    return module;
  });
  return wasmModule;
}
