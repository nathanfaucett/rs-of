import type { SyncRole, SyncTransport } from "@ofsdk/file-system";

/** One ordered frame per owner send. Chunk size stays below the WebRTC minimum message limit. */
const CHUNK = 16_384 - 4;
const MAX_FRAME = 1_048_576;
const MAX_QUEUE = 2 * MAX_FRAME;
const SEND_LOW = MAX_FRAME / 2;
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
  let sending = false;
  let failure: Error | undefined;
  const fail = () => failure ?? new Error("Peer transport closed");
  const rejectFrame = (kind: "protocol" | "limit-exceeded", message: string) => {
    failure = Object.assign(new Error(message), { kind });
    close();
  };
  channel.bufferedAmountLowThreshold = SEND_LOW;
  function waitForSendCapacity() {
    return new Promise<void>((resolve, reject) => {
      const cleanup = () => {
        channel.removeEventListener("bufferedamountlow", ready);
        closed.removeEventListener("abort", abort);
      };
      const ready = () => {
        cleanup();
        resolve();
      };
      const abort = () => {
        cleanup();
        reject(fail());
      };
      channel.addEventListener("bufferedamountlow", ready);
      closed.addEventListener("abort", abort, { once: true });
      if (closed.aborted) abort();
      else if (channel.bufferedAmount <= SEND_LOW) ready();
    });
  }
  closed.addEventListener(
    "abort",
    () => {
      queue.length = 0;
      partial = undefined;
      rejectRead?.(fail());
      waiting = undefined;
      rejectRead = undefined;
    },
    { once: true }
  );
  channel.onmessage = ({ data }) => {
    if (closed.aborted) return;
    if (!(data instanceof ArrayBuffer) || data.byteLength < 4 || data.byteLength > CHUNK + 4)
      return rejectFrame("protocol", "Invalid peer frame chunk");
    const length = new DataView(data).getUint32(0);
    if (length > MAX_FRAME) return rejectFrame("limit-exceeded", "Peer frame exceeds size limit");
    if (data.byteLength - 4 !== Math.min(CHUNK, length - offset))
      return rejectFrame("protocol", "Invalid peer frame chunk length");
    if (!partial) {
      if (queue.length >= 128 || bytes + length > MAX_QUEUE)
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
    async send(frame) {
      const length = frame.byteLength;
      if (!(frame instanceof Uint8Array) || length > MAX_FRAME) {
        throw new Error("Invalid peer frame size");
      }
      if (closed.aborted || sending) {
        close();
        throw fail();
      }
      sending = true;
      try {
        if (channel.bufferedAmount > SEND_LOW) await waitForSendCapacity();
        if (closed.aborted) throw fail();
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
      } finally {
        sending = false;
      }
    },
    async receive() {
      if (closed.aborted || waiting) {
        close();
        throw fail();
      }
      const frame = queue.shift();
      if (frame) {
        bytes -= frame.length;
        return frame;
      }
      return new Promise((resolve, reject) => {
        waiting = resolve;
        rejectRead = reject;
      });
    },
  };
}
