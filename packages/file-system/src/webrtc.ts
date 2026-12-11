import type { FileSystem } from "./index.js";
import type { FileTransport } from "./sync.js";

export type RunFilesystemChannel = (
  content: boolean,
  work: (send: (frame: string) => Promise<void>, receive: () => Promise<string>) => Promise<void>
) => Promise<void>;

/** A browser requests metadata or one current file revision in separate admitted exchanges. */
export async function exchangeFilesystem(
  fs: FileSystem,
  remote: string,
  run: RunFilesystemChannel,
  operation: { kind: "metadata" } | { kind: "content"; path: string },
  signal?: AbortSignal
): Promise<void> {
  signal?.throwIfAborted();
  const content = operation.kind === "content";
  const lifetime = new AbortController();
  const active = signal ? AbortSignal.any([signal, lifetime.signal]) : lifetime.signal;
  try {
    await run(content, async (send, receive) => {
      let metadata: ((peer: string, frame: string) => void) | undefined;
      async function exchange(frame: string): Promise<string> {
        active.throwIfAborted();
        try {
          await send(frame);
          return await receive();
        } catch (error) {
          lifetime.abort(error);
          throw error;
        }
      }
      const bridge: FileTransport = {
        signal: active,
        peers: () => [remote],
        async send(peer, frame) {
          if (content || peer !== remote || !metadata) throw Error("Unexpected metadata request");
          metadata(peer, await exchange(frame));
        },
        async broadcast(frame) {
          await this.send(remote, frame);
        },
        subscribe(handler) {
          metadata = handler;
          return () => {
            metadata = undefined;
          };
        },
        async openSession(peer, request) {
          if (!content || peer !== remote) throw Error("Unexpected content request");
          return { opened: await exchange(`{"Open":${request}}`), request: exchange };
        },
        subscribeSessions() {
          return () => {};
        },
      };
      if (operation.kind === "metadata") await fs.reconcile(bridge, remote, true);
      else {
        await fs.fetch(bridge, operation.path);
        active.throwIfAborted();
        await send("filesystem-complete");
      }
    });
  } finally {
    lifetime.abort();
  }
}
