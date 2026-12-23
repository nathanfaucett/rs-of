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
const prefix = "#of-pair-v1=";
const protocol = "of/direct-peer-pairing/v1";
const encoder = new TextEncoder();

/**
 * One invitation in a one-time Room. `phrase` is the announcing device's Room phrase, so the
 * device that opens the link adopts the same private Room and signaling server.
 */
export type PairingInvitation = Readonly<{
  roomId: string;
  id: string;
  publicKey: string;
  phrase: string;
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
  phrase: string;
  identity: PeerIdentity;
  approvals: PeerApprovals;
  deviceName?: string;
  signal?: AbortSignal;
};

function validId(id: unknown): id is string {
  return typeof id === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(id);
}

export function pairingFragment({
  roomId,
  id,
  publicKey,
  phrase,
  signalingUrl,
}: PairingInvitation): string {
  const room = [roomId, id, publicKey, encodeURIComponent(normalizeRoomPhrase(phrase))].join(".");
  return `${prefix}${room}&signaling=${encodeURIComponent(signalingUrl)}`;
}

export function parsePairingFragment(fragment: string): PairingInvitation | undefined {
  if (!fragment.startsWith(prefix)) return undefined;
  const [room = "", url, extraField] = fragment.slice(prefix.length).split("&signaling=");
  const [roomId, id, publicKey, words, extra] = room.split(".");
  if (
    extra !== undefined ||
    extraField !== undefined ||
    !url ||
    !isRoomId(roomId) ||
    !validId(id) ||
    !isPeerKey(publicKey) ||
    typeof words !== "string"
  ) {
    throw new Error("Invalid pairing invitation");
  }
  const signalingUrl = decodeURIComponent(url);
  parseSignalingUrl(signalingUrl);
  return {
    roomId,
    id,
    publicKey,
    phrase: normalizeRoomPhrase(decodeURIComponent(words)),
    signalingUrl,
  };
}

/**
 * A single temporary exchange in a one-time Room. Only the device that announces itself
 * reviews and approves the other key. The joining device admits the announced key as soon as
 * the signed accept arrives, because it trusted the invitation link it opened. Both ACLs
 * still hold the key before any transport opens.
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

  static async invite(options: Options): Promise<PeerPairing> {
    // Pairing rides on a fresh one-time UUID Room, never on the Room the pair will sync in.
    const id = crypto.randomUUID();
    const room = await SignalingRoom.join(options.signalingUrl, id, {}, options.signal);
    return new PeerPairing(room, options);
  }

  static async request(
    local: Omit<Options, "signalingUrl" | "phrase">,
    invitation: PairingInvitation
  ): Promise<PeerPairing> {
    const { signalingUrl, phrase } = invitation;
    const options = { ...local, signalingUrl, phrase };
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
        phrase: this.#options.phrase,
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
      await this.#options.approvals.add(peer.publicKey);
      if (!this.#active()) return;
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
    deviceName: string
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
      ])
    );
  }

  async #send(kind: MessageKind, peer: Peer): Promise<void> {
    const publicKey = this.#options.identity.publicKey;
    const deviceName =
      kind === "request" || kind === "accept" ? (this.#options.deviceName ?? "").slice(0, 80) : "";
    const signature = await this.#options.identity.sign(
      this.#bytes(kind, { id: this.#room.id, publicKey }, peer, deviceName)
    );
    if (!this.#active()) throw new Error("Pairing has ended");
    this.#room.send(peer.id, {
      protocol,
      kind,
      publicKey,
      signature: hex(signature),
      deviceName,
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
    const { kind, publicKey, signature, deviceName, protocol: name } = p;
    if (typeof deviceName !== "string" || deviceName.length > 80) return;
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
      const bytes = this.#bytes(kind, peer, { id: this.#room.id, publicKey: localKey }, deviceName);
      if (
        !(await verifyPeerSignature(publicKey, bytes, signature)) ||
        !this.#active() ||
        this.#state !== state
      )
        return;
      if (kind === "finish") this.#end("complete");
      else if (kind === "reject") this.#end("rejected");
      else {
        this.#peerName = deviceName.replace(/[\p{Cc}\p{Bidi_Control}]/gu, "").trim();
        if (this.#inviting) {
          this.#peer = peer;
          this.#publish({
            status: "review",
            publicKey,
            deviceName: this.#peerName,
          });
        } else this.#admit(peer);
      }
    } finally {
      this.#verifying = false;
      this.#checkPeer();
    }
  }

  /**
   * The joining device admits the announced key from the invitation it opened. Its
   * approval is local and durable; a lost accept leaves it waiting, never approved.
   */
  #admit(peer: Peer): void {
    this.#peer = peer;
    this.#publish({ status: "confirming" });
    void (async () => {
      try {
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
