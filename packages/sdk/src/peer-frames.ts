import type { SyncRole, SyncTransport } from "@ofsdk/file-system";

/** One ordered frame per owner send. Chunk size stays below the WebRTC minimum message limit. */
const CHUNK = 16_384 - 4;
const MAX_FRAME = 1_048_576;
const MAX_QUEUE = 2 * MAX_FRAME;
const MAX_FRAMES = 128;
/** A message with this length tells the sender that the reader took one frame. */
const READ = 0xffffffff;
export interface PeerConnection extends SyncTransport {
  readonly role: SyncRole;
  readonly closed: AbortSignal;
  readonly failure?: Error | undefined;
  close(): void;
}
export function frameConnection(
  channel: RTCDataChannel,
  role: PeerConnection["role"],
  closed: AbortSignal,
  close: () => void
): PeerConnection {
  const queue: Uint8Array[] = [];
  let bytes = 0,
    offset = 0,
    partial: Uint8Array | undefined;
  let waiting: ((frame: Uint8Array) => void) | undefined,
    rejectRead: ((error: Error) => void) | undefined;
  const unread: number[] = [];
  let unreadBytes = 0,
    wake: (() => void) | undefined,
    sending = Promise.resolve();
  let failure: Error | undefined;
  const fail = () => failure ?? new Error("Peer transport closed");
  const rejectFrame = (kind: "protocol" | "limit-exceeded", message: string) => {
    failure = Object.assign(new Error(message), { kind, retryable: false });
    close();
  };
  closed.addEventListener(
    "abort",
    () => {
      queue.length = 0;
      partial = undefined;
      rejectRead?.(fail());
      waiting = undefined;
      rejectRead = undefined;
      wake?.();
    },
    { once: true }
  );
  const acknowledge = () => {
    const message = new Uint8Array(4);
    new DataView(message.buffer).setUint32(0, READ);
    try {
      channel.send(message);
    } catch {
      close();
    }
  };
  const transmit = async (frame: Uint8Array) => {
    const length = frame.length;
    while (!closed.aborted && (unread.length >= MAX_FRAMES || unreadBytes + length > MAX_QUEUE))
      await new Promise<void>((resolve) => (wake = resolve));
    if (closed.aborted) throw fail();
    unread.push(length);
    unreadBytes += length;
    try {
      let i = 0;
      do {
        const part = frame.subarray(i, i + CHUNK);
        const chunk = new Uint8Array(part.length + 4);
        new DataView(chunk.buffer).setUint32(0, length);
        chunk.set(part, 4);
        channel.send(chunk);
        i += CHUNK;
      } while (i < length);
    } catch {
      close();
      throw fail();
    }
  };
  channel.onmessage = ({ data }) => {
    if (closed.aborted) return;
    if (!(data instanceof ArrayBuffer) || data.byteLength < 4 || data.byteLength > CHUNK + 4)
      return rejectFrame("protocol", "Invalid peer frame chunk");
    const length = new DataView(data).getUint32(0);
    if (length === READ) {
      const read = unread.shift();
      if (read === undefined || data.byteLength !== 4)
        return rejectFrame("protocol", "Unexpected peer frame acknowledgement");
      unreadBytes -= read;
      wake?.();
      return;
    }
    if (length > MAX_FRAME) return rejectFrame("limit-exceeded", "Peer frame exceeds size limit");
    if (data.byteLength - 4 !== Math.min(CHUNK, length - offset))
      return rejectFrame("protocol", "Invalid peer frame chunk length");
    if (!partial) {
      if (queue.length >= MAX_FRAMES || bytes + length > MAX_QUEUE)
        return rejectFrame("limit-exceeded", "Peer frame queue exceeds capacity");
      partial = new Uint8Array(length);
    }
    if (partial.length !== length)
      return rejectFrame("protocol", "Peer frame size changed between chunks");
    partial.set(new Uint8Array(data, 4), offset);
    offset += data.byteLength - 4;
    if (offset === length) {
      const frame = partial;
      partial = undefined;
      offset = 0;
      if (waiting) {
        const done = waiting;
        waiting = undefined;
        rejectRead = undefined;
        done(frame);
        acknowledge();
      } else {
        queue.push(frame);
        bytes += length;
      }
    }
  };
  return {
    role,
    closed,
    get failure() {
      return failure;
    },
    canApply: () => !closed.aborted,
    close,
    send(frame) {
      if (!(frame instanceof Uint8Array) || frame.byteLength > MAX_FRAME)
        return Promise.reject(new Error("Invalid peer frame size"));
      if (closed.aborted) return Promise.reject(fail());
      // The caller can reuse its buffer while this frame waits for the reader.
      const copy = frame.slice();
      // One frame at a time, so chunks of concurrent sends do not interleave.
      const sent = sending.then(() => transmit(copy));
      sending = sent.catch(() => {});
      return sent;
    },
    async receive() {
      if (closed.aborted || waiting) {
        close();
        throw fail();
      }
      const frame = queue.shift();
      if (frame) {
        bytes -= frame.length;
        acknowledge();
        return frame;
      }
      return new Promise((resolve, reject) => {
        waiting = resolve;
        rejectRead = reject;
      });
    },
  };
}
