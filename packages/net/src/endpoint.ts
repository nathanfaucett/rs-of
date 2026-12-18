// ── Endpoint ────────────────────────────────────────────────────────────────

import { Mesh } from "./mesh.js";
import type { EndpointId, EndpointOptions, PairingOffer, Unsubscribe } from "./types.js";
import { ClosedError, NotReadyError } from "./types.js";
import type { WasmWebServer } from "./wasm.js";
import { loadWasm } from "./wasm.js";

/** A browser mesh endpoint. */
export class Endpoint {
  /** Resolves when the endpoint is connected and ready to use. */
  readonly ready: Promise<void>;

  /** Mesh communication handle. Await `ready` first. */
  get mesh(): Mesh {
    this.assertNotClosed();
    if (!this.meshHandle) throw new NotReadyError();
    return this.meshHandle;
  }

  private meshHandle?: Mesh;

  private server!: WasmWebServer;
  private closing?: Promise<void>;
  private initializing: boolean = true;

  private pendingListeners: Array<() => void> = [];
  private pendingPeerAdds: EndpointId[] = [];
  private pendingPeerRemoves: EndpointId[] = [];
  private pendingPairingEnabled: boolean | null = null;

  constructor(options: EndpointOptions = {}) {
    this.ready = this.init(options);
    // Callers can observe the failure through ready without an unhandled rejection.
    this.ready.catch(() => {});
  }

  private async init(options: EndpointOptions): Promise<void> {
    try {
      const { WebServer } = await loadWasm();
      this.assertNotClosed();
      const server = await WebServer.create(options.secretKey ?? null, options.relayUrls ?? []);
      try {
        this.assertNotClosed();
        this.server = server;
        this.flushPending();
        this.meshHandle = new Mesh(server, () => this.closing !== undefined);
      } catch (error) {
        await server.close();
        throw error;
      }
    } finally {
      this.initializing = false;
      this.pendingListeners = [];
      this.pendingPeerAdds = [];
      this.pendingPeerRemoves = [];
      this.pendingPairingEnabled = null;
    }
  }

  private assertNotClosed(): void {
    if (this.closing !== undefined) throw new ClosedError();
  }

  private assertReady(): void {
    if (!this.meshHandle) throw new NotReadyError();
  }

  private assertConfigurable(): void {
    this.assertNotClosed();
    if (!this.initializing) this.assertReady();
  }

  private flushPending(): void {
    for (const fn of this.pendingListeners) fn();
    for (const id of this.pendingPeerAdds) this.server.add_peer(id);
    for (const id of this.pendingPeerRemoves) this.server.remove_peer(id);
    if (this.pendingPairingEnabled !== null) {
      this.server.set_pairing_enabled(this.pendingPairingEnabled);
    }
  }

  /** This endpoint's ID. Await `ready` first. */
  get id(): EndpointId {
    this.assertNotClosed();
    this.assertReady();
    return this.server.endpoint_id() as EndpointId;
  }

  // peers ──────────────────────────────────────────────────────────────────

  /** Allowlisted peer IDs (inventory, not live connection state).
   * Await `ready` first.
   */
  get peers(): EndpointId[] {
    this.assertNotClosed();
    this.assertReady();
    return this.server.peers() as EndpointId[];
  }

  addPeer(id: EndpointId): void {
    this.assertConfigurable();
    if (this.meshHandle) {
      this.server.add_peer(id);
    } else {
      this.pendingPeerAdds.push(id);
    }
  }

  removePeer(id: EndpointId): void {
    this.assertConfigurable();
    if (this.meshHandle) {
      this.server.remove_peer(id);
    } else {
      this.pendingPeerRemoves.push(id);
    }
  }

  // pairing ──────────────────────────────────────────────────────────────────

  /** Enable or disable accepting pairing offers. */
  set pairingEnabled(enabled: boolean) {
    this.assertConfigurable();
    if (this.meshHandle) {
      this.server.set_pairing_enabled(enabled);
    } else {
      this.pendingPairingEnabled = enabled;
    }
  }

  /** Send a pairing offer. Resolves with the peer's reply. */
  async pair(to: EndpointId, payload: Uint8Array): Promise<Uint8Array> {
    this.assertNotClosed();
    await this.ready;
    this.assertNotClosed();
    return this.server.send_pairing_offer(to, payload);
  }

  /** Listen for incoming pairing offers. Returns an unsubscribe function. */
  onPairingOffer(listener: (offer: PairingOffer) => void): Unsubscribe {
    this.assertConfigurable();
    const register = () => {
      const handle = this.server.subscribe_pairing_offers((offerHandle, remote, payload) => {
        listener({
          remote: remote as EndpointId,
          payload,
          reply: async (replyPayload) => {
            this.assertNotClosed();
            await this.server.reply_to_pairing_offer(offerHandle, replyPayload);
          },
        });
      });
      return () => {
        if (!this.closing) this.server.unsubscribe_pairing_offers(handle);
      };
    };
    if (this.meshHandle) return register();
    let active = true;
    let unsubscribe: Unsubscribe | undefined;
    this.pendingListeners.push(() => {
      if (active) unsubscribe = register();
    });
    return () => {
      active = false;
      unsubscribe?.();
    };
  }

  // lifecycle ────────────────────────────────────────────────────────────────

  /** Prevent new operations and wait for endpoint shutdown. */
  close(): Promise<void> {
    this.closing ??= this.ready.then(
      () => this.server.close(),
      () => {}
    );
    return this.closing;
  }
}
