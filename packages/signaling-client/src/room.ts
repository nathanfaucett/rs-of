type Metadata = Readonly<Record<string, unknown>>;
export type RoomPeer = Readonly<{ id: string; metadata: Metadata }>;
export type RoomMessage = Readonly<{ from: string; payload: unknown }>;

const MAX_SEND_BYTES = 32_768;
const MAX_BUFFERED_SEND_BYTES = 65_536;
const encoder = new TextEncoder();

function object(value: unknown): value is Metadata {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function roomPeer(value: unknown): RoomPeer | undefined {
  if (!object(value)) return undefined;
  const { id, metadata } = value;
  if (typeof id === "string" && object(metadata)) {
    return Object.freeze({ id, metadata: Object.freeze(metadata) });
  }
  return undefined;
}

const SYNC_ROOM_ID = /^[0-9a-f]{64}$/;
const PAIRING_ROOM_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

/** Every signaling server serves the WebSocket endpoint at this path. */
const SIGNALING_PATH = "/v1/ws";

/**
 * A Room ID is either a private sync Room key or a one-time pairing UUID. Only the
 * pairing UUID is short, because a pairing Room holds nothing but public keys.
 */
export function isRoomId(value: unknown): value is string {
  return typeof value === "string" && (SYNC_ROOM_ID.test(value) || PAIRING_ROOM_ID.test(value));
}

function validateSignalingCredentials(url: URL): void {
  if (!url.username && !url.password) return;
  if (!url.username || !url.password) throw new Error("Invalid signaling URL");
  try {
    decodeURIComponent(url.username);
    decodeURIComponent(url.password);
  } catch {
    throw new Error("Invalid signaling URL");
  }
}

/**
 * Parse a signaling server base URL: `wss://signal.example.com` with optional
 * `username:password` credentials and a mount path. No query or fragment. The client
 * appends the well-known WebSocket path itself.
 */
function parseSignalingBaseUrl(value: string): URL {
  try {
    const url = new URL(value.trim());
    if (
      (url.protocol === "wss:" ||
        (url.protocol === "ws:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname))) &&
      !url.pathname.replace(/\/+$/, "").endsWith(SIGNALING_PATH) &&
      !url.search &&
      !url.hash
    ) {
      validateSignalingCredentials(url);
      return url;
    }
  } catch {
    // Do not expose configuration or message contents in errors.
  }
  throw new Error("Invalid signaling URL");
}

/** Validate a base URL and return the full WebSocket URL the Room join uses. */
export function parseSignalingUrl(value: string): URL {
  const url = parseSignalingBaseUrl(value);
  url.pathname = url.pathname.replace(/\/+$/, "") + SIGNALING_PATH;
  return url;
}

/**
 * Verify that a signaling server answers a Room join. Used before a saved URL
 * is trusted for pairing or sync. Joins a one-off Room and leaves at once.
 */
export async function checkSignalingUrl(value: string, timeoutMs = 8000): Promise<void> {
  const base = parseSignalingBaseUrl(value);
  const id = new Uint8Array(32);
  crypto.getRandomValues(id);
  const room = [...id].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const joined = await SignalingRoom.join(base.href, room, {}, controller.signal);
    joined.close();
  } finally {
    clearTimeout(timer);
  }
}

/** One joined v1 Room. Messages are addressed to connection IDs, never to trusted keys. */
export class SignalingRoom {
  readonly roomId: string;
  readonly #socket: WebSocket;
  readonly #end = new AbortController();
  readonly #roster = new Map<string, RoomPeer>();
  readonly #watchers = new Set<() => void>();
  readonly #messages = new Set<(message: RoomMessage) => void>();
  readonly #errors = new Set<() => void>();
  #id = "";

  static async join(
    url: string,
    roomId: string,
    metadata: Metadata = {},
    signal?: AbortSignal
  ): Promise<SignalingRoom> {
    if (!isRoomId(roomId)) throw new Error("Invalid Room ID");
    if (signal?.aborted) throw new Error("Room join canceled");
    const join = JSON.stringify({ type: "join", room: roomId, metadata });
    if (encoder.encode(join).length > MAX_SEND_BYTES) throw new Error("Room metadata is too large");
    const room = new SignalingRoom(parseSignalingUrl(url), roomId);
    const listeners = { signal: room.closed };
    let timeout: ReturnType<typeof setTimeout> | undefined;
    try {
      return await new Promise<SignalingRoom>((resolve, reject) => {
        room.closed.addEventListener("abort", () => reject(new Error("Could not join Room")), {
          once: true,
        });
        timeout = setTimeout(() => room.close(), 8000);
        signal?.addEventListener("abort", () => room.close(), listeners);
        room.#socket.addEventListener("open", () => room.#socket.send(join), listeners);
        room.#socket.addEventListener(
          "message",
          ({ data }) => {
            let value: unknown;
            try {
              if (typeof data !== "string" || data.length > 1_048_576) throw new Error();
              value = JSON.parse(data);
            } catch {
              room.close();
              return;
            }
            if (!object(value)) {
              room.close();
              return;
            }
            if (room.id) {
              room.#receive(value);
              return;
            }
            const { type, id, peers } = value;
            if (type !== "joined" || typeof id !== "string" || !id || !Array.isArray(peers)) {
              room.close();
              return;
            }
            for (const entry of peers) {
              const peer = roomPeer(entry);
              if (!peer) {
                room.close();
                return;
              }
              room.#roster.set(peer.id, peer);
            }
            room.#id = id;
            resolve(room);
          },
          listeners
        );
      });
    } finally {
      clearTimeout(timeout);
    }
  }

  private constructor(url: URL, roomId: string) {
    this.roomId = roomId;
    this.#socket = new WebSocket(url);
    const options = { signal: this.closed };
    this.#socket.addEventListener("error", () => this.close(), options);
    this.#socket.addEventListener("close", () => this.close(), options);
  }

  get id(): string {
    return this.#id;
  }
  get closed(): AbortSignal {
    return this.#end.signal;
  }
  get peers(): readonly RoomPeer[] {
    return [...this.#roster.values()];
  }

  watch(listener: () => void): () => void {
    if (!this.closed.aborted) this.#watchers.add(listener);
    return () => this.#watchers.delete(listener);
  }

  onMessage(listener: (message: RoomMessage) => void): () => void {
    if (!this.closed.aborted) this.#messages.add(listener);
    return () => this.#messages.delete(listener);
  }

  /** Observe generic Room errors. Events do not identify or acknowledge individual sends. */
  onError(listener: () => void): () => void {
    if (!this.closed.aborted) this.#errors.add(listener);
    return () => this.#errors.delete(listener);
  }

  /** Queue a send locally. This does not confirm delivery. */
  send(to: string, payload: unknown): void {
    if (this.closed.aborted || this.#socket.readyState !== WebSocket.OPEN) {
      throw new Error("Room is disconnected");
    }
    const message = JSON.stringify({ type: "send", to, payload });
    const size = encoder.encode(message).length;
    if (size > MAX_SEND_BYTES || this.#socket.bufferedAmount + size > MAX_BUFFERED_SEND_BYTES) {
      throw new Error("Room send limit exceeded");
    }
    this.#socket.send(message);
  }

  close(): void {
    if (this.closed.aborted) return;
    this.#roster.clear();
    this.#end.abort(new Error("Room disconnected"));
    this.#socket.close();
    const watchers = [...this.#watchers];
    this.#watchers.clear();
    this.#messages.clear();
    this.#errors.clear();
    for (const watcher of watchers) watcher();
  }

  #receive(message: Metadata): void {
    const { type, id, from, payload, code, peer: entry } = message;
    switch (type) {
      case "peer_joined": {
        const peer = roomPeer(entry);
        if (!peer) return;
        this.#roster.set(peer.id, peer);
        break;
      }
      case "peer_left":
        if (typeof id !== "string" || !this.#roster.delete(id)) return;
        break;
      case "message": {
        if (typeof from === "string" && "payload" in message) {
          for (const listener of this.#messages) listener({ from, payload });
        }
        return;
      }
      case "error":
        if (
          typeof code === "string" &&
          ["invalid_message", "payload_too_large", "unavailable", "rate_limit"].includes(code)
        ) {
          for (const listener of this.#errors) listener();
        }
        return;
      default:
        return;
    }
    for (const watcher of this.#watchers) watcher();
  }
}
