import {
  type StorageFileSystemFrames,
  StorageOperationError,
  StorageUnavailableError,
} from "./index.js";

const MAX_FRAME_BYTES = 1024 * 1024;
const MAX_INBOX_BYTES = 2 * MAX_FRAME_BYTES;

export function fileSystemFrames(socket: WebSocket, signal: AbortSignal): StorageFileSystemFrames {
  const listeners = new AbortController();
  const inbox: Uint8Array[] = [];
  let inboxBytes = 0;
  let failure: Error | undefined;
  let waiting: { resolve(frame: Uint8Array): void; reject(error: Error): void } | undefined;
  const closed = () => new StorageUnavailableError("Storage File System sync socket closed");

  function close(error = closed()) {
    failure ??= error;
    inbox.length = 0;
    inboxBytes = 0;
    end();
    if (socket.readyState < 2) socket.close();
  }

  function end() {
    listeners.abort();
    if (waiting) {
      failure ??= closed();
      waiting.reject(failure);
    }
    waiting = undefined;
  }

  const events = { signal: listeners.signal };
  socket.binaryType = "arraybuffer";
  socket.addEventListener(
    "message",
    ({ data }) => {
      if (!(data instanceof ArrayBuffer) || data.byteLength > MAX_FRAME_BYTES) {
        close(
          new StorageOperationError(
            data instanceof ArrayBuffer ? 413 : 400,
            "Invalid Storage File System sync frame"
          )
        );
        return;
      }
      const frame = new Uint8Array(data);
      if (waiting) {
        waiting.resolve(frame);
        waiting = undefined;
      } else if (inbox.length >= 128 || inboxBytes + frame.byteLength > MAX_INBOX_BYTES) {
        close(new StorageOperationError(413, "Storage File System sync inbox limit exceeded"));
      } else {
        inbox.push(frame);
        inboxBytes += frame.byteLength;
      }
    },
    events
  );
  socket.addEventListener("error", () => close(), events);
  socket.addEventListener(
    "close",
    ({ code, reason }) => {
      // A normal server close can follow a receipt before the local metadata commit ends.
      if (code === 1000) end();
      else if (code === 1002)
        close(new StorageOperationError(400, reason || "Invalid File System sync frame"));
      else if (code === 1007)
        close(new StorageOperationError(422, reason || "Invalid File System sync data"));
      else if (code === 1009)
        close(new StorageOperationError(413, reason || "File System sync capacity exceeded"));
      else if (code === 1008)
        close(new StorageOperationError(403, reason || "File System sync access denied"));
      else close();
    },
    events
  );
  signal.addEventListener("abort", () => close(), events);
  if (signal.aborted) close();

  return {
    get failure() {
      return failure;
    },
    canApply: () => !signal.aborted && !failure,
    async send(frame) {
      signal.throwIfAborted();
      if (failure || socket.readyState !== WebSocket.OPEN) throw failure ?? closed();
      if (frame.byteLength > MAX_FRAME_BYTES) throw new Error("Invalid File System sync frame");
      socket.send(frame);
    },
    async receive() {
      signal.throwIfAborted();
      if (failure) throw failure;
      const frame = inbox.shift();
      if (frame) {
        inboxBytes -= frame.byteLength;
        return frame;
      }
      if (listeners.signal.aborted) {
        failure = closed();
        throw failure;
      }
      if (waiting) throw new Error("File System sync already has a pending read");
      return new Promise((resolve, reject) => {
        waiting = { resolve, reject };
      });
    },
    close: () => close(),
  };
}
