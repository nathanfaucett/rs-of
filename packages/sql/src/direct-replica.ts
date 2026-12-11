import { loadWasm, type WasmSqlDatabase } from "./wasm.js";

interface Attempt {
  free(): void;
}

interface DirectPeer {
  free(): void;
  public_key(): Uint8Array;
  backup_approvals(): Promise<Uint8Array>;
  approve(key: Uint8Array): Promise<void>;
  revoke(key: Uint8Array): Promise<void>;
  register_validated_sql(
    store: string,
    database: WasmSqlDatabase,
    policy: string,
    validate: (stage: WasmSqlDatabase) => Promise<void>
  ): void;
  publish_signal(key: Uint8Array, id: string, attempt: Attempt): Promise<void>;
  lookup_signal(key: Uint8Array): Promise<unknown>;
  synchronize(key: Uint8Array, store: string, attempt: Attempt, answer?: string): Promise<void>;
}

interface DirectModule {
  WebRtcChainPeer: {
    create_local(name: string, chain: string, protocol: string): Promise<DirectPeer>;
    open_local(name: string, chain: string, protocol: string): Promise<DirectPeer>;
    open_or_create_local(name: string, chain: string, protocol: string): Promise<DirectPeer>;
    restore_local(
      name: string,
      chain: string,
      protocol: string,
      previousKey: Uint8Array,
      approvals: Uint8Array,
      signal: AbortSignal
    ): Promise<DirectPeer>;
  };
  WebRtcChainAttempt: {
    gather(ice: RTCConfiguration, offer?: string): Promise<Attempt>;
  };
}

/** Load the optional Chain transport without requiring it in the standard SQL build. */
export async function loadDirectReplica(): Promise<DirectModule> {
  const wasm = await loadWasm();
  if (!("WebRtcChainPeer" in wasm) || !("WebRtcChainAttempt" in wasm)) {
    throw new Error("This SQL build does not include direct sync.");
  }
  return wasm as typeof wasm & DirectModule;
}

export type { DirectPeer };
