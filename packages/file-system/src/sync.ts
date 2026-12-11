/** JSON text in the `offs` filesystem protocol, not a JavaScript object. */
export type FileFrame = string;
export type Unsubscribe = () => void;

export interface FileSession {
  readonly opened: FileFrame;
  request(operation: FileFrame): Promise<FileFrame>;
}

/** A caller-owned transport. Only authenticated peers may supply frames. */
export interface FileTransport {
  readonly signal: AbortSignal;
  peers(): readonly string[];
  send(peer: string, frame: FileFrame): Promise<void>;
  broadcast(frame: FileFrame): Promise<void>;
  subscribe(handler: (peer: string, frame: FileFrame) => void): Unsubscribe;
  openSession(peer: string, request: FileFrame): Promise<FileSession>;
  subscribeSessions(
    handler: (peer: string, operation: FileFrame, respond: (frame: FileFrame) => void) => void
  ): Unsubscribe;
}

export class FileSyncError extends Error {
  readonly kind: "cancelled" | "exchange";

  constructor(kind: FileSyncError["kind"], cause: unknown) {
    super(cause instanceof Error ? cause.message : String(cause), { cause });
    this.name = "FileSyncError";
    this.kind = kind;
  }
}

export type WasmFileTransport = FileTransport & { closed(): Promise<void> };

export async function withFileTransport<T>(
  transport: FileTransport,
  owner: AbortSignal,
  run: (bridge: WasmFileTransport) => Promise<T>
): Promise<T> {
  const signal = AbortSignal.any([owner, transport.signal]);
  if (signal.aborted) throw new FileSyncError("cancelled", signal.reason);
  let close: () => void = () => {};
  const closed = new Promise<void>((resolve) => {
    close = resolve;
  });
  signal.addEventListener("abort", close, { once: true });
  try {
    return await run({
      signal,
      closed: () => closed,
      peers: () => transport.peers(),
      send: (peer, frame) => transport.send(peer, frame),
      broadcast: (frame) => transport.broadcast(frame),
      subscribe: (handler) => transport.subscribe(handler),
      openSession: async (peer, request) => {
        const session = await transport.openSession(peer, request);
        return { opened: session.opened, request: (frame) => session.request(frame) };
      },
      subscribeSessions: (handler) => transport.subscribeSessions(handler),
    });
  } catch (cause) {
    throw new FileSyncError(signal.aborted ? "cancelled" : "exchange", cause);
  } finally {
    signal.removeEventListener("abort", close);
  }
}
