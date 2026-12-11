const MAX_FRAME_BYTES = 1024 * 1024;
const MAX_INBOX_BYTES = 2 * MAX_FRAME_BYTES;

export type FileSystemSyncTarget =
  | { mode: "metadata" }
  | { mode: "upload" | "download"; path: string };

export interface StorageFileSystemFrames {
  send(frame: Uint8Array): Promise<void>;
  receive(): Promise<Uint8Array>;
  canApply(): boolean;
  close(): void;
}

export function fileSystemFrames(socket: WebSocket, signal: AbortSignal): StorageFileSystemFrames {
  const listeners = new AbortController();
  const inbox: Uint8Array[] = [];
  let inboxBytes = 0;
  let failure: Error | undefined;
  let waiting: { resolve(frame: Uint8Array): void; reject(error: Error): void } | undefined;
  const closed = () => new Error("Storage File System sync socket closed");

  function close(error = closed()) {
    failure ??= error;
    inbox.length = 0;
    inboxBytes = 0;
    end();
    if (socket.readyState < 2) socket.close();
  }

  function end() {
    listeners.abort();
    waiting?.reject(failure ?? closed());
    waiting = undefined;
  }

  const events = { signal: listeners.signal };
  socket.binaryType = "arraybuffer";
  socket.addEventListener(
    "message",
    ({ data }) => {
      if (!(data instanceof ArrayBuffer) || data.byteLength > MAX_FRAME_BYTES) {
        close(new Error("Invalid Storage File System sync frame"));
        return;
      }
      const frame = new Uint8Array(data);
      if (waiting) {
        waiting.resolve(frame);
        waiting = undefined;
      } else if (inbox.length >= 128 || inboxBytes + frame.byteLength > MAX_INBOX_BYTES) {
        close(new Error("Storage File System sync inbox limit exceeded"));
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
    ({ code }) => {
      // A normal server close can follow a receipt before the local metadata commit ends.
      if (code === 1000) end();
      else close();
    },
    events
  );
  signal.addEventListener("abort", () => close(), events);
  if (signal.aborted) close();

  return {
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
      if (listeners.signal.aborted) throw closed();
      if (waiting) throw new Error("File System sync already has a pending read");
      return new Promise((resolve, reject) => {
        waiting = { resolve, reject };
      });
    },
    close: () => close(),
  };
}
