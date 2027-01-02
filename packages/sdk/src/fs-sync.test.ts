import type { FileSystem, SyncTransport } from "@ofsdk/file-system";
import { describe, expect, it, vi } from "vitest";
import { type FileSystemPeer, type FileSystemSyncStatus, watchFileSystemSync } from "./fs-sync.js";
import type { PeerConnection } from "./peer-frames.js";

type FakeFile = { revision: string; content?: Uint8Array };

class FakeFileSystem {
  readonly files = new Map<string, FakeFile>();
  readonly listeners = new Set<() => void>();

  async write(path: string, content: Uint8Array): Promise<void> {
    this.files.set(path, {
      revision: crypto.randomUUID(),
      content: content.slice(),
    });
    this.notify();
  }

  onMetadataChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private notify(): void {
    for (const listener of [...this.listeners]) listener();
  }

  async read(path: string): Promise<Uint8Array> {
    const file = this.files.get(path);
    if (!file?.content) throw new Error("content unavailable");
    return file.content;
  }

  async hasContent(path: string): Promise<boolean> {
    return this.files.get(path)?.content !== undefined;
  }

  async isCurrent(path: string, revision: string): Promise<boolean> {
    return this.files.get(path)?.revision === revision;
  }

  async attach(_peer: string): Promise<this> {
    return this;
  }

  localChanged(): boolean {
    return false;
  }

  acknowledge(): void {}

  close(): void {}

  async selectContent() {
    return {
      files: [...this.files].map(([path, { revision, content }]) => ({
        path,
        revision,
        hasContent: content !== undefined,
      })),
    };
  }

  async exchangeMetadata(frames: SyncTransport): Promise<void> {
    const mine = [...this.files.entries()].map(([path, file]) => [path, file.revision]);
    await frames.send(encode({ kind: "meta", files: mine }));
    const message = decode(await frames.receive());
    if (message.kind !== "meta") throw new Error("expected metadata");
    for (const [path, revision] of message.files) {
      if (!this.files.has(path)) this.files.set(path, { revision });
    }
  }

  async fetchFile(path: string, frames: SyncTransport): Promise<void> {
    if (this.files.get(path)?.content) return;
    await frames.send(encode({ kind: "fetch", path }));
    const message = decode(await frames.receive());
    if (message.kind !== "content" || message.path !== path) throw new Error("expected content");
    this.files.set(path, {
      revision: this.files.get(path)?.revision ?? "",
      content: message.content,
    });
  }

  async serveFile(path: string, frames: SyncTransport): Promise<void> {
    const request = decode(await frames.receive());
    if (request.kind !== "fetch" || request.path !== path) throw new Error("path mismatch");
    const content = this.files.get(path)?.content;
    if (!content) throw new Error("no content");
    await frames.send(encode({ kind: "content", path, content }));
  }
}

function encode(value: unknown): Uint8Array {
  return new TextEncoder().encode(
    JSON.stringify(value, (_, v) => (v instanceof Uint8Array ? { $bytes: [...v] } : v))
  );
}

type WireMessage =
  | { kind: "meta"; files: [string, string][] }
  | { kind: "fetch"; path: string }
  | { kind: "content"; path: string; content: Uint8Array };

function decode(frame: Uint8Array): WireMessage {
  return JSON.parse(new TextDecoder().decode(frame), (_, v) =>
    v?.$bytes ? Uint8Array.from(v.$bytes) : v
  ) as WireMessage;
}

type Loopback = PeerConnection & {
  peer?: Loopback;
  push(frame: Uint8Array): void;
};

function loopbackPair(): [PeerConnection, PeerConnection] {
  const make = (role: PeerConnection["role"]): Loopback => {
    const queue: Uint8Array[] = [];
    let waiting: ((frame: Uint8Array) => void) | undefined;
    const closed = new AbortController();
    const conn: Loopback = {
      role,
      closed: closed.signal,
      canApply: () => !closed.signal.aborted,
      close() {
        if (closed.signal.aborted) return;
        closed.abort();
        conn.peer?.close();
      },
      async send(frame) {
        if (!conn.peer) throw new Error("loopback not paired");
        setTimeout(() => {
          if (!closed.signal.aborted) conn.peer?.push(frame);
        }, 0);
      },
      async receive() {
        const frame = queue.shift();
        if (frame) return frame;
        return new Promise((resolve) => {
          waiting = resolve;
        });
      },
      push(frame) {
        const done = waiting;
        waiting = undefined;
        if (done) done(frame);
        else queue.push(frame);
      },
    };
    return conn;
  };
  const left = make("initiator");
  const right = make("responder");
  left.peer = right;
  right.peer = left;
  return [left, right];
}

/** Connects two fake file systems; connections pair by scope in call order. */
function fakePeer(
  fs: FakeFileSystem,
  other: FakeFileSystem,
  id: string,
  otherId: string
): FileSystemPeer {
  return {
    peers: () => [otherId],
    connect: (_peer, _scope, signal) =>
      new Promise<PeerConnection>((resolve, reject) => {
        signal.addEventListener("abort", () => reject(signal.reason ?? new Error("aborted")), {
          once: true,
        });
        // The watcher connects once per side in the same order; pair the calls.
        pending.push({ fs, other, id, otherId, resolve, reject });
        pump();
      }),
  };
}

const pending: {
  fs: FakeFileSystem;
  other: FakeFileSystem;
  id: string;
  otherId: string;
  resolve: (c: PeerConnection) => void;
  reject: (e: unknown) => void;
}[] = [];
let pairing = false;
function pump() {
  if (pairing) return;
  pairing = true;
  queueMicrotask(() => {
    pairing = false;
    while (pending.length >= 2) {
      const a = pending.shift();
      const b = pending.shift();
      if (!a || !b) break;
      const [left, right] = loopbackPair();
      a.resolve(left);
      b.resolve(right);
    }
  });
}

function makeWatcher(fs: FakeFileSystem, other: FakeFileSystem, id: string, otherId: string) {
  const statuses: FileSystemSyncStatus[] = [];
  const scopes: string[] = [];
  const peer = fakePeer(fs, other, id, otherId);
  const connect = peer.connect;
  peer.connect = (remote, scope, signal) => {
    scopes.push(scope.protocol);
    return connect(remote, scope, signal);
  };
  const controller = new AbortController();
  const watcher = watchFileSystemSync(fs as unknown as FileSystem, peer, {
    store: "test-store",
    signal: controller.signal,
    onStatus: (status) => statuses.push(status),
  });
  return { watcher, statuses, controller, scopes };
}

async function waitForFile(files: FakeFileSystem, path: string): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (files.files.get(path)?.content) return;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error(`${path} never arrived`);
}

async function waitForRound(statuses: FileSystemSyncStatus[]): Promise<void> {
  for (let i = 0; i < 200; i++) {
    const last = statuses.at(-1);
    if (last?.status === "synced" || last?.status === "error") return;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error(`no round completed: ${JSON.stringify(statuses)}`);
}

describe("watchFileSystemSync", () => {
  it("exchanges metadata then pulls missing content and reports synced", async () => {
    const left = new FakeFileSystem();
    const right = new FakeFileSystem();
    await left.write("/a.txt", new Uint8Array([1, 2, 3]));
    await left.write("\0", new Uint8Array([4, 5]));
    await left.write("\uFEFFname", new Uint8Array([6, 7]));
    const a = makeWatcher(left, right, "aa", "bb");
    const b = makeWatcher(right, left, "bb", "aa");
    await waitForRound(a.statuses);
    await waitForRound(b.statuses);
    await a.watcher.close();
    await b.watcher.close();
    expect(a.scopes).toHaveLength(1);
    expect(b.scopes).toHaveLength(1);
    expect(await right.read("/a.txt")).toEqual(new Uint8Array([1, 2, 3]));
    expect(await right.read("\0")).toEqual(new Uint8Array([4, 5]));
    expect(await right.read("\uFEFFname")).toEqual(new Uint8Array([6, 7]));
    expect(a.statuses.at(-1)).toEqual({ status: "synced" });
    expect(b.statuses.at(-1)).toEqual({ status: "synced" });
  }, 15_000);

  it("wakes each side on its own local write without a caller-supplied wake", async () => {
    const left = new FakeFileSystem();
    const right = new FakeFileSystem();
    const a = makeWatcher(left, right, "aa", "bb");
    const b = makeWatcher(right, left, "bb", "aa");
    await waitForRound(a.statuses);
    await waitForRound(b.statuses);
    await left.write("/left.txt", new Uint8Array([1]));
    await right.write("/right.txt", new Uint8Array([2]));
    await waitForFile(left, "/right.txt");
    await waitForFile(right, "/left.txt");
    await a.watcher.close();
    await b.watcher.close();
    expect(await right.read("/left.txt")).toEqual(new Uint8Array([1]));
    expect(await left.read("/right.txt")).toEqual(new Uint8Array([2]));
  }, 15_000);

  it("waits for admitted work on close without opening another file session", async () => {
    const fs = new FakeFileSystem();
    await fs.write("/local.txt", new Uint8Array([1]));
    let enter = () => {};
    let resume = () => {};
    const entered = new Promise<void>((resolve) => {
      enter = resolve;
    });
    const resumed = new Promise<void>((resolve) => {
      resume = resolve;
    });
    const select = fs.selectContent.bind(fs);
    fs.selectContent = async () => {
      enter();
      await resumed;
      return select();
    };
    const [metadata, remote] = loopbackPair();
    await remote.send(encode({ kind: "meta", files: [] }));
    await remote.send(new Uint8Array([0]));
    let connections = 0;
    const watcher = watchFileSystemSync(
      fs as unknown as FileSystem,
      {
        peers: () => ["remote"],
        async connect() {
          if (++connections === 1) return metadata;
          throw new Error("Unexpected connection after close");
        },
      },
      {
        store: "test-store",
        signal: new AbortController().signal,
        onStatus() {},
      }
    );
    await entered;
    let closed = false;
    const closing = watcher.close().then(() => {
      closed = true;
    });
    await Promise.resolve();
    expect(closed).toBe(false);
    resume();
    await closing;
    expect(connections).toBe(1);
    expect(await fs.read("/local.txt")).toEqual(new Uint8Array([1]));
  });

  it("retries a closed transport while the peer is still approved", async () => {
    const fs = new FakeFileSystem();
    let connections = 0;
    const attach = vi.spyOn(fs, "attach");
    fs.exchangeMetadata = async (frames) => {
      if (connections === 1) {
        (frames as PeerConnection).close();
        throw Object.assign(new Error("cannot apply"), { kind: "rejected", retryable: true });
      }
      throw Object.assign(new Error("metadata capacity"), {
        kind: "limit-exceeded",
        retryable: false,
      });
    };

    vi.useFakeTimers();
    const watcher = watchFileSystemSync(
      fs as unknown as FileSystem,
      {
        peers: () => ["remote"],
        async connect() {
          connections++;
          return loopbackPair()[0];
        },
      },
      { store: "test-store", signal: new AbortController().signal, onStatus() {} }
    );
    try {
      await vi.advanceTimersByTimeAsync(60_000);
      expect(connections).toBe(2);
      expect(attach).toHaveBeenCalledTimes(1);
      await fs.write("/local.txt", Uint8Array.of(1));
      await vi.advanceTimersByTimeAsync(0);
      expect(connections).toBe(3);
    } finally {
      await watcher.close();
      vi.useRealTimers();
    }
  });

  async function connectionsAfter(exchange: (fs: FakeFileSystem, round: number) => Promise<void>) {
    const fs = new FakeFileSystem();
    let connections = 0;
    fs.exchangeMetadata = async () => {
      await exchange(fs, connections);
      throw Object.assign(new Error("stop"), { kind: "denied", retryable: false });
    };
    vi.useFakeTimers();
    const watcher = watchFileSystemSync(
      fs as unknown as FileSystem,
      {
        peers: () => ["remote"],
        async connect() {
          connections++;
          return loopbackPair()[0];
        },
      },
      { store: "test-store", signal: new AbortController().signal, onStatus() {} }
    );
    try {
      await vi.advanceTimersByTimeAsync(60_000);
      return connections;
    } finally {
      await watcher.close();
      vi.useRealTimers();
    }
  }

  it("retries a rejected exchange without parking the peer", async () => {
    const connections = await connectionsAfter(async (_fs, round) => {
      if (round === 1)
        throw Object.assign(new Error("stale"), { kind: "rejected", retryable: true });
    });
    expect(connections).toBe(2);
  });

  it("does not park a peer when a local change arrives during the failing round", async () => {
    const connections = await connectionsAfter(async (fs, round) => {
      if (round === 1) await fs.write("/local.txt", Uint8Array.of(1));
    });
    expect(connections).toBe(2);
  });

  it("restores the retry budget on a wake that arrives between retries", async () => {
    const fs = new FakeFileSystem();
    let attempts = 0;
    let wake = () => {};
    fs.exchangeMetadata = async () => {
      if (++attempts <= 22)
        throw Object.assign(new Error("interrupted"), {
          kind: "connect",
          retryable: true,
        });
    };
    const onStatus = vi.fn();

    vi.useFakeTimers();
    const watcher = watchFileSystemSync(
      fs as unknown as FileSystem,
      {
        peers: () => ["remote"],
        watch(listener) {
          wake = listener;
          return () => {};
        },
        async connect() {
          const [connection] = loopbackPair();
          return { ...connection, role: "initiator", receive: async () => Uint8Array.of(0) };
        },
      },
      { store: "test-store", signal: new AbortController().signal, onStatus }
    );
    try {
      // Nineteen retries are spent while the peer is unreachable.
      await vi.advanceTimersByTimeAsync(38_000);
      wake();
      await vi.advanceTimersByTimeAsync(10_000);
      expect(attempts).toBeGreaterThan(22);
    } finally {
      await watcher.close();
      vi.useRealTimers();
    }
  });

  it("reports pending content when no peer has it and detaches without deleting", async () => {
    const left = new FakeFileSystem();
    const right = new FakeFileSystem();
    // Metadata exists on right but content exists nowhere.
    right.files.set("/orphan.txt", { revision: "r1" });
    const a = makeWatcher(left, right, "aa", "bb");
    const b = makeWatcher(right, left, "bb", "aa");
    await waitForRound(a.statuses);
    await waitForRound(b.statuses);
    await a.watcher.close();
    await b.watcher.close();
    expect(b.statuses.some((s) => s.status === "error")).toBe(true);
    expect(right.files.has("/orphan.txt")).toBe(true);
  }, 15_000);
});
