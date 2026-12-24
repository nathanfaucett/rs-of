import {
  isRoomId,
  parseSignalingUrl,
  type RoomMessage,
  SignalingRoom,
} from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import { hex, isPeerKey, type PeerIdentity, verifyPeerSignature } from "./peer-identity.js";
import { normalizeRoomPhrase } from "./peer-room-id.js";

const lifetime = 5 * 60_000;
export const pairingQueryKey = "of-pair";
const protocol = "of/direct-peer-pairing/v2";
const encoder = new TextEncoder();

/** A public address for a one-time pairing exchange. */
export type PairingInvitation = Readonly<{
  roomId: string;
  id: string;
  publicKey: string;
  signalingUrl: string;
}>;
/** `review` is reached only on the device that announces itself. */
export type PairingState =
  | { status: "waiting" }
  | { status: "review" | "complete"; publicKey: string; deviceName: string }
  | { status: "confirming" | "waiting-for-confirmation" }
  | { status: "rejected" | "canceled" | "expired" | "incomplete" };

type MessageKind = "request" | "accept" | "finish" | "reject";
type Peer = Pick<PairingInvitation, "id" | "publicKey">;
type Options = {
  signalingUrl: string;
  /** The announcing device's Room phrase, carried to the joining device. */
  phrase?: string;
  adopt?: (phrase: string) => Promise<boolean>;
  identity: PeerIdentity;
  approvals: PeerApprovals;
  deviceName?: string;
  signal?: AbortSignal;
};

function validId(id: unknown): id is string {
  return typeof id === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(id);
}

export function pairingQuery({
  roomId,
  id,
  publicKey,
  signalingUrl,
}: PairingInvitation): URLSearchParams {
  const room = [roomId, id, publicKey].join(".");
  return new URLSearchParams({ [pairingQueryKey]: room, signaling: signalingUrl });
}

export function parsePairingQuery(query: URLSearchParams): PairingInvitation | undefined {
  const room = query.get(pairingQueryKey);
  if (room === null) return undefined;
  const signalingUrl = query.get("signaling");
  const [roomId, id, publicKey, extra] = room.split(".");
  if (
    extra !== undefined ||
    query.getAll(pairingQueryKey).length !== 1 ||
    query.getAll("signaling").length !== 1 ||
    !signalingUrl ||
    !isRoomId(roomId) ||
    !validId(id) ||
    !isPeerKey(publicKey)
  ) {
    throw new Error("Invalid pairing invitation");
  }
  parseSignalingUrl(signalingUrl);
  return {
    roomId,
    id,
    publicKey,
    signalingUrl,
  };
}

/**
 * A single temporary exchange in a one-time Room. Only the device that announces itself
 * reviews the other key. The signed request and accept authenticate ephemeral encryption keys.
 * The joining device must adopt the encrypted Room phrase before either peer records approval.
 */
export class PeerPairing {
  readonly #room: SignalingRoom;
  readonly #options: Options;
  readonly #inviting: boolean;
  readonly #deadline = Date.now() + lifetime;
  readonly #timer: ReturnType<typeof setTimeout>;
  readonly #watchers = new Set<(state: PairingState) => void>();
  #state: PairingState = { status: "waiting" };
  #peer: Peer | undefined;
  #peerName = "";
  #ended: boolean = false;
  #verifying: boolean = false;

  #exchange?: CryptoKeyPair;
  #remoteKey = "";

  async #cipher(publicKey: string) {
    const exchange = this.#exchange;
    if (!exchange) throw new Error("Missing pairing key");
    const key = await crypto.subtle.importKey(
      "jwk",
      JSON.parse(publicKey),
      {
        name: "ECDH",
        namedCurve: "P-256",
      },
      false,
      []
    );
    return crypto.subtle.deriveKey(
      { name: "ECDH", public: key },
      exchange.privateKey,
      { name: "AES-GCM", length: 256 },
      false,
      ["encrypt", "decrypt"]
    );
  }

  async #payload(kind: MessageKind): Promise<string> {
    if (kind !== "request" && kind !== "accept") return "";
    this.#exchange = await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, false, [
      "deriveKey",
    ]);
    const key = JSON.stringify(await crypto.subtle.exportKey("jwk", this.#exchange.publicKey));
    if (kind === "request") return JSON.stringify([key]);
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const ciphertext = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv },
      await this.#cipher(this.#remoteKey),
      encoder.encode(this.#options.phrase)
    );
    return JSON.stringify([key, Array.from(iv), Array.from(new Uint8Array(ciphertext))]);
  }

  static async invite(options: Options & { phrase: string }): Promise<PeerPairing> {
    // Pairing rides on a fresh one-time UUID Room, never on the Room the pair will sync in.
    const id = crypto.randomUUID();
    const room = await SignalingRoom.join(options.signalingUrl, id, {}, options.signal);
    return new PeerPairing(room, options);
  }

  static async request(
    local: Omit<Options, "signalingUrl" | "phrase" | "adopt"> & {
      adopt: NonNullable<Options["adopt"]>;
    },
    invitation: PairingInvitation
  ): Promise<PeerPairing> {
    const options = { ...local, signalingUrl: invitation.signalingUrl };
    if (
      !isPeerKey(invitation.publicKey) ||
      invitation.publicKey === options.identity.publicKey ||
      !validId(invitation.id)
    ) {
      throw new Error("Invalid pairing invitation");
    }
    const room = await SignalingRoom.join(
      options.signalingUrl,
      invitation.roomId,
      {},
      options.signal
    );
    const pairing = new PeerPairing(room, options, invitation);
    try {
      if (!room.peers.some(({ id }) => id === invitation.id)) throw new Error();
      await pairing.#send("request", invitation);
      return pairing;
    } catch {
      pairing.#end("incomplete");
      throw new Error("Invitation is no longer available");
    }
  }

  private constructor(room: SignalingRoom, options: Options, peer?: Peer) {
    this.#room = room;
    this.#options = options;
    this.#peer = peer;
    this.#inviting = !peer;
    this.#timer = setTimeout(() => this.#end("expired"), lifetime);
    room.closed.addEventListener(
      "abort",
      () => this.#end(options.signal?.aborted ? "canceled" : "incomplete"),
      { once: true }
    );
    room.onError(() => this.#end("incomplete"));
    room.onMessage((message) => void this.#receive(message));
    room.watch(() => this.#checkPeer());
    if (room.closed.aborted) this.#end("incomplete");
  }

  get invitation(): PairingInvitation | undefined {
    if (this.#inviting && this.#active()) {
      return {
        roomId: this.#room.roomId,
        id: this.#room.id,
        publicKey: this.#options.identity.publicKey,
        signalingUrl: this.#options.signalingUrl,
      };
    }
    return undefined;
  }

  watch(listener: (state: PairingState) => void): () => void {
    if (!this.#ended) this.#watchers.add(listener);
    listener(this.#state);
    return () => this.#watchers.delete(listener);
  }

  async confirm(): Promise<void> {
    const peer = this.#peer;
    if (!peer || !this.#active() || this.#state.status !== "review" || !this.#inviting) return;
    this.#publish({ status: "confirming" });
    try {
      this.#publish({ status: "waiting-for-confirmation" });
      await this.#send("accept", peer);
    } catch {
      this.#end("incomplete");
      throw new Error("Could not complete pairing");
    }
  }

  async reject(): Promise<void> {
    const peer = this.#peer;
    if (!peer || !this.#active()) return;
    // The joining device cancels while it waits for the announced approval.
    const state = this.#state.status;
    if (state !== "review" && !(state === "waiting" && !this.#inviting)) return;
    this.#publish({ status: "confirming" });
    try {
      await this.#send("reject", peer);
    } finally {
      this.#end("rejected");
    }
  }

  cancel(): void {
    this.#end("canceled");
  }

  #active(): boolean {
    if (!this.#ended && Date.now() >= this.#deadline) this.#end("expired");
    return !this.#ended;
  }

  #end(status: "complete" | "rejected" | "canceled" | "expired" | "incomplete"): void {
    if (this.#ended) return;
    this.#ended = true;
    clearTimeout(this.#timer);
    this.#room.close();
    const peer = this.#peer;
    if (status === "complete" && peer) {
      this.#publish({
        status,
        publicKey: peer.publicKey,
        deviceName: this.#peerName,
      });
    } else {
      this.#publish({ status: status === "complete" ? "incomplete" : status });
    }
    this.#watchers.clear();
  }

  #checkPeer(): void {
    if (
      this.#peer &&
      !this.#verifying &&
      !this.#room.peers.some(({ id }) => id === this.#peer?.id)
    ) {
      this.#end("incomplete");
    }
  }

  #publish(state: PairingState): void {
    this.#state = Object.freeze(state);
    for (const listener of this.#watchers) listener(state);
  }

  #bytes(
    kind: MessageKind,
    sender: Peer,
    recipient: Peer,
    deviceName: string,
    exchange: string
  ): Uint8Array<ArrayBuffer> {
    return encoder.encode(
      JSON.stringify([
        protocol,
        this.#room.roomId,
        kind,
        sender.id,
        sender.publicKey,
        recipient.id,
        recipient.publicKey,
        deviceName,
        exchange,
      ])
    );
  }

  async #send(kind: MessageKind, peer: Peer): Promise<void> {
    const publicKey = this.#options.identity.publicKey;
    const deviceName =
      kind === "request" || kind === "accept" ? (this.#options.deviceName ?? "").slice(0, 80) : "";
    const exchange = await this.#payload(kind);
    const signature = await this.#options.identity.sign(
      this.#bytes(kind, { id: this.#room.id, publicKey }, peer, deviceName, exchange)
    );
    if (!this.#active()) throw new Error("Pairing has ended");
    this.#room.send(peer.id, {
      protocol,
      kind,
      publicKey,
      signature: hex(signature),
      deviceName,
      exchange,
    });
  }

  async #receive({ from, payload }: RoomMessage): Promise<void> {
    if (
      !this.#active() ||
      this.#verifying ||
      !validId(from) ||
      !payload ||
      typeof payload !== "object"
    )
      return;
    const p = payload as Record<string, unknown>;
    const { kind, publicKey, signature, deviceName, exchange, protocol: name } = p;
    if (typeof deviceName !== "string" || deviceName.length > 80) return;
    if (typeof exchange !== "string" || exchange.length > 4096) return;
    const localKey = this.#options.identity.publicKey;
    if (name !== protocol || !isPeerKey(publicKey) || publicKey === localKey) return;
    if (kind !== "request" && kind !== "accept" && kind !== "finish" && kind !== "reject") return;
    const state = this.#state;
    if (this.#peer && (this.#peer.id !== from || this.#peer.publicKey !== publicKey)) return;
    if (state.status === "waiting") {
      if (this.#inviting ? kind !== "request" : kind !== "accept" && kind !== "reject") return;
    } else if (state.status === "review") {
      if (kind !== "reject") return;
    } else if (state.status === "waiting-for-confirmation") {
      if (kind !== "finish" && kind !== "reject") return;
    } else return;
    const peer = { id: from, publicKey };
    this.#verifying = true;
    try {
      const bytes = this.#bytes(
        kind,
        peer,
        { id: this.#room.id, publicKey: localKey },
        deviceName,
        exchange
      );
      if (
        !(await verifyPeerSignature(publicKey, bytes, signature)) ||
        !this.#active() ||
        this.#state !== state
      )
        return;
      if (kind === "finish") {
        await this.#options.approvals.add(peer.publicKey);
        this.#end("complete");
      } else if (kind === "reject") this.#end("rejected");
      else {
        this.#peerName = deviceName.replace(/[\p{Cc}\p{Bidi_Control}]/gu, "").trim();
        if (this.#inviting) {
          [this.#remoteKey] = JSON.parse(exchange);
          this.#peer = peer;
          this.#publish({
            status: "review",
            publicKey,
            deviceName: this.#peerName,
          });
        } else {
          const [key, iv, ciphertext] = JSON.parse(exchange);
          const plaintext = await crypto.subtle.decrypt(
            { name: "AES-GCM", iv: Uint8Array.from(iv) },
            await this.#cipher(key),
            Uint8Array.from(ciphertext)
          );
          if (this.#active())
            this.#admit(peer, normalizeRoomPhrase(new TextDecoder().decode(plaintext)));
        }
      }
    } catch {
      this.#end("incomplete");
    } finally {
      this.#verifying = false;
      this.#checkPeer();
    }
  }

  /**
   * The joining device admits the announced key from the invitation it opened. Its
   * approval is local and durable; a lost accept leaves it waiting, never approved.
   */
  #admit(peer: Peer, phrase: string): void {
    this.#peer = peer;
    this.#publish({ status: "confirming" });
    void (async () => {
      try {
        if (!(await this.#options.adopt?.(phrase))) {
          if (this.#active()) await this.#send("reject", peer);
          this.#end("rejected");
          return;
        }
        if (!this.#active()) return;
        await this.#options.approvals.add(peer.publicKey);
        if (!this.#active()) return;
        await this.#send("finish", peer);
        this.#end("complete");
      } catch {
        this.#end("incomplete");
      }
    })();
  }
}
