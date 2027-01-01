import { afterEach, expect, test, vi } from "vitest";
import { SyncClient } from "./index.js";
import fixtures from "./wire-fixtures.json";

const bytes = (hex: string) =>
  Uint8Array.from(hex.match(/../g) ?? [], (v) => Number.parseInt(v, 16));
const identity = {
  storeId: "11111111-1111-1111-1111-111111111111",
  replicaId: "22222222-2222-2222-2222-222222222222",
  creationEpoch: 300n,
  schemaFingerprint: new Uint8Array(32).fill(0x33),
};

class TestSocket extends EventTarget {
  static latest: TestSocket;
  static reply: string = fixtures.acceptBidirectional;
  static echo: boolean = true;
  static open: boolean = true;
  binaryType = "blob";
  sent: Uint8Array[] = [];
  readyState = 0;
  readonly url: string;
  constructor(url: string) {
    super();
    this.url = url;
    TestSocket.latest = this;
    queueMicrotask(() => {
      if (TestSocket.open) {
        this.readyState = 1;
        this.dispatchEvent(new Event("open"));
      }
    });
  }
  send(data: Uint8Array) {
    this.sent.push(data);
    if (this.sent.length === 1 && TestSocket.echo) this.receive(fixtures.hello);
    if (this.sent.length === 2 && TestSocket.reply) this.receive(TestSocket.reply);
  }
  receive(hex: string) {
    queueMicrotask(() =>
      this.dispatchEvent(new MessageEvent("message", { data: bytes(hex).buffer }))
    );
  }
  close() {
    this.readyState = 3;
    this.dispatchEvent(new Event("close"));
  }
}
afterEach(() => {
  vi.unstubAllGlobals();
  TestSocket.reply = fixtures.acceptBidirectional;
  TestSocket.echo = true;
  TestSocket.open = true;
});
const client = () => {
  vi.stubGlobal("WebSocket", TestSocket);
  return new SyncClient({
    storageApiUrl: "https://node.test/storage",
    tokenProvider: () => "idp-token-é",
  });
};

test("attaches with the storage server Postcard handshake, not the incompatible Rust client tags", async () => {
  vi.stubGlobal("WebSocket", TestSocket);
  const tokenProvider = vi.fn(() => "idp-token-é");
  const session = await new SyncClient({
    storageApiUrl: "https://node.test/storage/",
    tokenProvider,
  }).attach({ identity, direction: "Push" });
  expect(TestSocket.latest.url).toBe("wss://node.test/storage/sync/ws");
  expect(TestSocket.latest.binaryType).toBe("arraybuffer");
  expect(TestSocket.latest.sent).toEqual([bytes(fixtures.hello), bytes(fixtures.attachPush)]);
  expect(tokenProvider).toHaveBeenCalledTimes(1);
  expect(session.result).toEqual({
    status: "attached",
    requestedDirection: "Push",
    grantedDirection: "Bidirectional",
    backendReplicaId: "44444444-4444-4444-4444-444444444444",
    sessionId: "55555555-5555-5555-5555-555555555555",
    maxFrameBytes: 1048584,
    maxSessionBytes: 67108864n,
  });
  session.close();
});

test("sends the supplied Resource ID in the attach frame", async () => {
  const storeId = "12345678-1234-1234-1234-123456789abc";
  TestSocket.echo = false;
  const session = await client().attach({ identity: { ...identity, storeId }, direction: "Push" });
  try {
    expect(TestSocket.latest.sent[1]?.slice(7, 24)).toEqual(
      bytes("1012345678123412341234123456789abc")
    );
  } finally {
    session.close();
  }
});

test("keeps the attached socket usable for opaque ofdb SQL messages without claiming a backup", async () => {
  vi.stubGlobal("WebSocket", TestSocket);
  const session = await new SyncClient({
    storageApiUrl: "https://node.test/storage",
    tokenProvider: () => "idp-token-é",
  }).attach({ identity, direction: "Pull" });
  TestSocket.latest.receive(fixtures.owner);
  expect(await session.receive()).toEqual(Uint8Array.of(7, 8, 9));
  session.send(Uint8Array.of(7, 8, 9));
  expect(TestSocket.latest.sent[2]).toEqual(bytes(fixtures.owner));
  expect(session.result.status).toBe("attached");
  const pending = session.receive();
  session.close();
  await expect(pending).rejects.toMatchObject({ code: "cancelled" });
});

test.each(["Push", "Pull", "Bidirectional"] as const)(
  "requests and reports %s",
  async (direction) => {
    TestSocket.reply = fixtures[`accept${direction}`];
    const session = await client().attach({ identity, direction });
    expect(TestSocket.latest.sent[1]).toEqual(bytes(fixtures[`attach${direction}`]));
    expect(session.result.requestedDirection).toBe(direction);
    expect(session.result.grantedDirection).toBe(direction);
    session.close();
  }
);

test.each([
  ["unauthorized", "auth"],
  ["rejected", "auth"],
  ["unavailable", "unavailable"],
  ["malformed", "protocol"],
  ["internal", "protocol"],
] as const)("reports %s without exposing server details", async (reply, code) => {
  TestSocket.reply = fixtures[reply];
  await expect(client().attach({ identity, direction: "Push" })).rejects.toMatchObject({
    name: "SyncError",
    code,
    message: expect.not.stringContaining("private server details"),
  });
  expect(TestSocket.latest.readyState).toBe(3);
});

test("rejects a grant that does not permit the requested direction", async () => {
  TestSocket.reply = fixtures.acceptPull;
  await expect(client().attach({ identity, direction: "Push" })).rejects.toMatchObject({
    code: "protocol",
    message: "Requested sync direction not granted",
  });
});

test.each(["", "   "])("rejects an empty token before opening a socket", async (token) => {
  const factory = vi.fn();
  vi.stubGlobal("WebSocket", factory);
  await expect(
    new SyncClient({
      storageApiUrl: "https://node.test/storage",
      tokenProvider: () => token,
    }).attach({ identity, direction: "Push" })
  ).rejects.toMatchObject({ code: "auth" });
  expect(factory).not.toHaveBeenCalled();
});

test("does not expose token provider errors", async () => {
  await expect(
    new SyncClient({
      storageApiUrl: "https://node.test/storage",
      tokenProvider: () => {
        throw new Error("secret-token");
      },
    }).attach({ identity, direction: "Push" })
  ).rejects.toMatchObject({
    code: "auth",
    message: "Could not obtain sync access token",
  });
});

const rejected = (status: number) => Object.assign(new Error("secret-token"), { status });
test.each([
  ["a fetch failure", new TypeError("fetch failed"), "unavailable"],
  ["a timeout", new DOMException("slow", "TimeoutError"), "unavailable"],
  ["an OIDC network error", Object.assign(new Error(), { code: "NETWORK_ERROR" }), "unavailable"],
  ["a wrapped failure", new Error("down", { cause: new TypeError("fetch failed") }), "unavailable"],
  ["an OIDC outage", Object.assign(new Error(), { details: { status: 502 } }), "unavailable"],
  ["status 408", rejected(408), "unavailable"],
  ["status 429", rejected(429), "unavailable"],
  ["status 503", rejected(503), "unavailable"],
  ["status 400", rejected(400), "auth"],
  ["status 401", rejected(401), "auth"],
  [
    "a rejection with a network cause",
    Object.assign(new Error("no", { cause: new TypeError("fetch failed") }), { status: 403 }),
    "auth",
  ],
])("reports %s of the token request as its own kind", async (_, failure, code) => {
  const factory = vi.fn();
  vi.stubGlobal("WebSocket", factory);
  const error = await new SyncClient({
    storageApiUrl: "https://node.test/storage",
    tokenProvider: () => Promise.reject(failure),
  })
    .attach({ identity, direction: "Push" })
    .catch((cause: unknown) => cause);
  expect(error).toMatchObject({ code, message: "Could not obtain sync access token" });
  expect((error as Error).cause).toBeUndefined();
  expect(factory).not.toHaveBeenCalled();
});

test("cancels while the token provider is pending and never opens a socket later", async () => {
  const controller = new AbortController();
  const factory = vi.fn();
  vi.stubGlobal("WebSocket", factory);
  let supply: (token: string) => void = () => {};
  const tokenProvider = vi.fn(
    () =>
      new Promise<string>((resolve) => {
        supply = resolve;
      })
  );
  const pending = new SyncClient({
    storageApiUrl: "https://node.test",
    tokenProvider,
  }).attach({ identity, direction: "Push", signal: controller.signal });
  expect(tokenProvider).toHaveBeenCalledWith(controller.signal);
  controller.abort();
  await expect(pending).rejects.toMatchObject({ code: "cancelled" });
  supply("secret-token");
  await Promise.resolve();
  expect(factory).not.toHaveBeenCalled();
});

test("rechecks the caller fence when a delayed token is ready, without an abort event", async () => {
  const factory = vi.fn();
  vi.stubGlobal("WebSocket", factory);
  let supply!: (token: string) => void;
  const token = new Promise<string>((resolve) => {
    supply = resolve;
  });
  let active = true;
  const pending = new SyncClient({
    storageApiUrl: "https://node.test",
    tokenProvider: () => token,
  }).attach({
    identity,
    direction: "Bidirectional",
    checkActive: () => active,
  });
  active = false;
  supply("storage-token");
  await expect(pending).rejects.toMatchObject({ code: "cancelled" });
  expect(factory).not.toHaveBeenCalled();
});

test("cancels a stalled connection", async () => {
  TestSocket.open = false;
  const controller = new AbortController();
  const pending = client().attach({
    identity,
    direction: "Push",
    signal: controller.signal,
  });
  await Promise.resolve();
  controller.abort();
  await expect(pending).rejects.toMatchObject({ code: "cancelled" });
  expect(TestSocket.latest.readyState).toBe(3);
});

test("cancels an attached session and rejects pending and future receives", async () => {
  const controller = new AbortController();
  const session = await client().attach({
    identity,
    direction: "Push",
    signal: controller.signal,
  });
  const pending = session.receive();
  controller.abort();
  await expect(pending).rejects.toMatchObject({ code: "cancelled" });
  await expect(session.receive()).rejects.toMatchObject({
    code: "cancelled",
  });
  expect(() => session.send(Uint8Array.of(1))).toThrow();
});

test.each(["close", "error"])("rejects a transport %s during attach", async (event) => {
  TestSocket.reply = "";
  const pending = client().attach({ identity, direction: "Push" });
  await Promise.resolve();
  TestSocket.latest.dispatchEvent(new Event(event));
  await expect(pending).rejects.toMatchObject({ code: "transport" });
});

test.each(["close", "error"])("rejects a pending receive on transport %s", async (event) => {
  const session = await client().attach({ identity, direction: "Push" });
  const pending = session.receive();
  TestSocket.latest.dispatchEvent(new Event(event));
  await expect(pending).rejects.toMatchObject({ code: "transport" });
});

test.each([
  "http://user:pass@node.test/storage",
  "https://node.test/storage?token=secret",
  "https://node.test/storage#secret",
  "file:///storage",
  "wss://node.test/storage",
])("rejects unsafe or unsupported API URL %s", (storageApiUrl) => {
  expect(() => new SyncClient({ storageApiUrl, tokenProvider: () => "token" })).toThrow();
});

test.each([
  ["http://localhost:8080/storage", "ws://localhost:8080/storage/sync/ws"],
  ["https://node.test/custom/storage///", "wss://node.test/custom/storage/sync/ws"],
  ["https://node.test", "wss://node.test/sync/ws"],
])("preserves the configured API prefix %s", async (storageApiUrl, expected) => {
  vi.stubGlobal("WebSocket", TestSocket);
  const session = await new SyncClient({
    storageApiUrl,
    tokenProvider: () => "token",
  }).attach({ identity, direction: "Push" });
  expect(TestSocket.latest.url).toBe(expected);
  session.close();
});

test.each([
  { ...identity, storeId: "not-a-uuid" },
  { ...identity, creationEpoch: -1n },
  { ...identity, creationEpoch: 18446744073709551616n },
  { ...identity, schemaFingerprint: new Uint8Array(31) },
])("rejects an invalid store identity without opening a socket", async (invalid) => {
  const factory = vi.fn();
  vi.stubGlobal("WebSocket", factory);
  await expect(
    new SyncClient({
      storageApiUrl: "https://node.test",
      tokenProvider: () => "token",
    }).attach({ identity: invalid, direction: "Push" })
  ).rejects.toMatchObject({ code: "protocol" });
  expect(factory).not.toHaveBeenCalled();
});

test.each(["version", "flags", "crc", "truncated", "trailing", "oversized", "text"])(
  "rejects %s frames and closes the socket",
  async (fault) => {
    TestSocket.reply = "";
    const pending = client().attach({ identity, direction: "Push" });
    await Promise.resolve();
    await Promise.resolve();
    let data: ArrayBuffer | string = bytes(fixtures.acceptPush).buffer;
    const view = new Uint8Array(data);
    if (fault === "version") view[0] = 2;
    if (fault === "flags") view[1] = 2;
    if (fault === "crc") {
      const index = view.length - 1;
      const value = view[index];
      if (value === undefined) throw new Error("Expected a non-empty sync frame");
      view[index] = value ^ 1;
    }
    if (fault === "truncated") data = data.slice(0, -1);
    if (fault === "trailing") data = new Uint8Array([...view, 0]).buffer;
    if (fault === "oversized") new DataView(data).setUint32(2, 16777217, true);
    if (fault === "text") data = "not binary";
    TestSocket.latest.dispatchEvent(new MessageEvent("message", { data }));
    await expect(pending).rejects.toMatchObject({ code: "protocol" });
    expect(TestSocket.latest.readyState).toBe(3);
  }
);

test("answers the server Ping using its actual Pong tag", async () => {
  TestSocket.reply = fixtures.ping;
  const pending = client().attach({ identity, direction: "Push" });
  await Promise.resolve();
  await Promise.resolve();
  await Promise.resolve();
  expect(TestSocket.latest.sent[2]).toEqual(bytes(fixtures.pong));
  TestSocket.latest.receive(fixtures.acceptPush);
  (await pending).close();
});

test("does not acquire credentials when the attach fence is closed", async () => {
  const tokenProvider = vi.fn();
  const socket = vi.fn();
  vi.stubGlobal("WebSocket", socket);
  const sync = new SyncClient({ storageApiUrl: "https://node.test/storage", tokenProvider });
  await expect(
    sync.attach({ identity, direction: "Pull", checkActive: () => false })
  ).rejects.toMatchObject({ code: "cancelled" });
  expect(tokenProvider).not.toHaveBeenCalled();
  expect(socket).not.toHaveBeenCalled();
});

test.each(["owner", "pong"])("fences %s sends after attach", async (kind) => {
  let active = true;
  const session = await client().attach({ identity, direction: "Push", checkActive: () => active });
  active = false;
  if (kind === "owner") expect(() => session.send(Uint8Array.of(7))).toThrow(/cancelled/);
  else {
    TestSocket.latest.receive(fixtures.ping);
    await Promise.resolve();
  }
  expect(TestSocket.latest.sent).toHaveLength(2);
  expect(session.failure?.code).toBe("cancelled");
  expect(TestSocket.latest.readyState).toBe(3);
});

test("rejects negotiated session limits already exceeded by the handshake", async () => {
  TestSocket.reply = fixtures.tinySession;
  await expect(client().attach({ identity, direction: "Push" })).rejects.toMatchObject({
    code: "protocol",
  });
  expect(TestSocket.latest.readyState).toBe(3);
});

test("counts the envelope in the negotiated frame limit", async () => {
  TestSocket.reply = fixtures.tinyFrame;
  const session = await client().attach({ identity, direction: "Push" });
  expect(() => session.send(new Uint8Array(14))).toThrow("Sync frame exceeds negotiated limit");
  expect(TestSocket.latest.readyState).toBe(3);
  await expect(session.receive()).rejects.toMatchObject({ code: "protocol" });
});

test("enforces the cumulative negotiated session budget", async () => {
  TestSocket.reply = fixtures.budget;
  const session = await client().attach({ identity, direction: "Push" });
  session.send(new Uint8Array(100));
  expect(() => session.send(new Uint8Array(200))).toThrow("Sync session exceeds byte limit");
  expect(TestSocket.latest.readyState).toBe(3);
});

test("rejects inbound owner messages above the negotiated frame limit", async () => {
  TestSocket.reply = fixtures.tinyFrame;
  const session = await client().attach({ identity, direction: "Push" });
  const pending = session.receive();
  TestSocket.latest.dispatchEvent(
    new MessageEvent("message", {
      data: bytes(fixtures.largeOwner).buffer,
    })
  );
  await expect(pending).rejects.toMatchObject({ code: "protocol" });
});

test("retains owner data received before the consumer starts reading", async () => {
  const session = await client().attach({ identity, direction: "Push" });
  TestSocket.latest.receive(fixtures.owner);
  TestSocket.latest.receive(fixtures.owner);
  await Promise.resolve();
  expect(await session.receive()).toEqual(Uint8Array.of(7, 8, 9));
  expect(await session.receive()).toEqual(Uint8Array.of(7, 8, 9));
  session.close();
});

test("reports authorization loss after attach", async () => {
  const session = await client().attach({ identity, direction: "Push" });
  const pending = session.receive();
  TestSocket.latest.receive(fixtures.owner);
  await expect(pending).resolves.toEqual(Uint8Array.of(7, 8, 9));
  expect(session.failure).toBeUndefined();
  TestSocket.latest.receive(fixtures.unauthorized);
  await Promise.resolve();
  expect(session.failure).toMatchObject({ code: "auth" });
  await expect(session.receive()).rejects.toMatchObject({ code: "auth" });
  expect(TestSocket.latest.readyState).toBe(3);
});

test("rejects oversized outgoing owner payloads as protocol errors and closes the session", async () => {
  const session = await client().attach({ identity, direction: "Push" });
  expect(() => session.send(new Uint8Array(1048584))).toThrowError(
    expect.objectContaining({ code: "protocol" })
  );
  expect(TestSocket.latest.readyState).toBe(3);
});

test.each(["invalidBoolean", "trailingPostcard", "wrongClientAbortTag"] as const)(
  "rejects malformed Postcard %s with a valid frame checksum",
  async (reply) => {
    TestSocket.reply = fixtures[reply];
    await expect(client().attach({ identity, direction: "Push" })).rejects.toMatchObject({
      code: "protocol",
    });
    expect(TestSocket.latest.readyState).toBe(3);
  }
);

test("preserves all u64 creation epoch bits in server-compatible messages", async () => {
  TestSocket.echo = false;
  const session = await client().attach({
    identity: { ...identity, creationEpoch: 18446744073709551615n },
    direction: "Push",
  });
  expect(TestSocket.latest.sent).toEqual([
    bytes(fixtures.maxEpochHello),
    bytes(fixtures.maxEpochAttach),
  ]);
  session.close();
});

test("decodes full-width server limits without rounding and caps them to local protocol limits", async () => {
  TestSocket.reply = fixtures.maxLimits;
  const session = await client().attach({ identity, direction: "Push" });
  expect(session.result.maxFrameBytes).toBe(1048584);
  expect(session.result.maxSessionBytes).toBe(67108864n);
  session.close();
});

test("obtains a fresh token for every attach", async () => {
  vi.stubGlobal("WebSocket", TestSocket);
  const tokenProvider = vi.fn(() => "idp-token-é");
  const shared = new SyncClient({
    storageApiUrl: "https://node.test/storage",
    tokenProvider,
  });
  (await shared.attach({ identity, direction: "Push" })).close();
  (await shared.attach({ identity, direction: "Pull" })).close();
  expect(tokenProvider).toHaveBeenCalledTimes(2);
});

test("delivers complete buffered owner messages before reporting remote close", async () => {
  const session = await client().attach({ identity, direction: "Pull" });
  TestSocket.latest.receive(fixtures.owner);
  await Promise.resolve();
  TestSocket.latest.dispatchEvent(new Event("close"));
  expect(await session.receive()).toEqual(Uint8Array.of(7, 8, 9));
  expect(session.failure).toBeUndefined();
  await expect(session.receive()).rejects.toMatchObject({
    code: "transport",
  });
});

test("preserves a large valid token in the binary attach request", async () => {
  vi.stubGlobal("WebSocket", TestSocket);
  const token = "a".repeat(131072);
  const session = await new SyncClient({
    storageApiUrl: "https://node.test/storage",
    tokenProvider: () => token,
  }).attach({ identity, direction: "Push" });
  const request = TestSocket.latest.sent[1];
  expect(request?.slice(75, 78)).toEqual(Uint8Array.of(128, 128, 8));
  expect(request?.slice(78, -5)).toEqual(new TextEncoder().encode(token));
  session.close();
}, 30_000);

test("reports malformed API URLs as a protocol error", () => {
  expect(
    () =>
      new SyncClient({
        storageApiUrl: "not a URL",
        tokenProvider: () => "token",
      })
  ).toThrowError(expect.objectContaining({ name: "SyncError", code: "protocol" }));
});

test("uses the server FirstUpload envelope and keeps SQL bytes opaque until the publish receipt", async () => {
  const session = await client().attachFirstUpload({ identity });
  const socket = TestSocket.latest;
  expect(socket.sent).toEqual([bytes(fixtures.hello), bytes(fixtures.firstUpload)]);
  session.send(Uint8Array.of(7, 8, 9));
  expect(socket.sent[2]).toEqual(bytes(fixtures.owner));
  socket.receive(fixtures.owner);
  socket.receive(fixtures.firstUploadPublished);
  await expect(session.receive()).resolves.toEqual(Uint8Array.of(7, 8, 9));
  socket.close();
  await expect(session.waitForPublish()).resolves.toBe("epoch:7");
  session.close();
});

test("exposes a populated destination at attach without sending SQL or falling back", async () => {
  TestSocket.reply = fixtures.destinationHasHistory;
  await expect(client().attachFirstUpload({ identity })).rejects.toMatchObject({
    code: "destination-has-history",
  });
  expect(TestSocket.latest.sent).toEqual([bytes(fixtures.hello), bytes(fixtures.firstUpload)]);
  expect(TestSocket.latest.readyState).toBe(3);
});

test("rejects a publish receipt delivered in place of an SQL message", async () => {
  const session = await client().attachFirstUpload({ identity });
  const pending = session.receive();
  TestSocket.latest.receive(fixtures.firstUploadPublished);
  await expect(pending).rejects.toMatchObject({ code: "protocol" });
  await expect(session.waitForPublish()).rejects.toMatchObject({
    code: "protocol",
  });
});

const publication = {
  operation: "66666666-6666-6666-6666-666666666666",
  expected: new Uint8Array(32).fill(0x77),
  candidate: new Uint8Array(32).fill(0x88),
};

test("revisioned Pull requires Pull and reports the revision after opaque SQL bytes", async () => {
  await expect(client().attachRevisionedPull({ identity })).rejects.toMatchObject({
    code: "protocol",
  });
  TestSocket.reply = fixtures.acceptPull;
  const session = await client().attachRevisionedPull({ identity });
  expect(TestSocket.latest.sent).toEqual([bytes(fixtures.hello), bytes(fixtures.revisionedPull)]);
  TestSocket.latest.receive(fixtures.owner);
  TestSocket.latest.receive(fixtures.snapshotRevision);
  await expect(session.receive()).resolves.toEqual(Uint8Array.of(7, 8, 9));
  await expect(session.waitForSnapshot()).resolves.toEqual({
    revision: publication.expected,
    watermark: undefined,
  });
});

test("compare publish only accepts a receipt for the exact operation and revisions", async () => {
  const session = await client().attachComparePublish({ identity, publication });
  expect(TestSocket.latest.sent).toEqual([bytes(fixtures.hello), bytes(fixtures.comparePublish)]);
  TestSocket.latest.receive(fixtures.comparePublished);
  await expect(session.waitForPublish()).resolves.toBe("epoch:7");
  const mismatched = await client().attachComparePublish({
    identity,
    publication: { ...publication, candidate: new Uint8Array(32) },
  });
  TestSocket.latest.receive(fixtures.comparePublished);
  await expect(mismatched.waitForPublish()).rejects.toMatchObject({ code: "protocol" });
  const stale = await client().attachComparePublish({ identity, publication });
  TestSocket.latest.receive(fixtures.destinationChanged);
  await expect(stale.waitForPublish()).rejects.toMatchObject({ code: "destination-changed" });
});

test.each([true, false])(
  "explicit receipt check returns %s without owner frames",
  async (published) => {
    const pending = client().checkPublication({ identity, publication });
    const previous = TestSocket.latest;
    await vi.waitFor(() => {
      expect(TestSocket.latest).not.toBe(previous);
      expect(TestSocket.latest.sent).toHaveLength(2);
    });
    expect(TestSocket.latest.sent).toEqual([
      bytes(fixtures.hello),
      bytes(fixtures.checkPublication),
    ]);
    TestSocket.latest.receive(published ? fixtures.publicationFound : fixtures.publicationNotFound);
    await expect(pending).resolves.toBe(published);
  }
);

test.each([
  ["resolutionPublished", true],
  ["resolutionCancelled", false],
  ["publicationNotFound", undefined],
  ["owner", undefined],
] as const)("checks the terminal response %s without sending history", async (reply, result) => {
  const previous = TestSocket.latest;
  const pending = client().resolvePublication({ identity, publication });
  const settled =
    result === undefined
      ? expect(pending).rejects.toMatchObject({ code: "protocol" })
      : expect(pending).resolves.toBe(result);
  await vi.waitFor(() => {
    expect(TestSocket.latest).not.toBe(previous);
    expect(TestSocket.latest.sent).toEqual([
      bytes(fixtures.hello),
      bytes(fixtures.resolvePublication),
    ]);
  });
  TestSocket.latest.receive(fixtures[reply]);
  await settled;
});

test("reports no watermark when the publication was not the only commit", async () => {
  const session = await client().attachFirstUpload({ identity });
  TestSocket.latest.receive(fixtures.firstUploadPublishedUnwatermarked);
  await expect(session.waitForPublish()).resolves.toBeUndefined();
});

test("reports a server that rejects this protocol version", async () => {
  TestSocket.reply = fixtures.unsupportedProtocol;
  await expect(client().attach({ identity, direction: "Push" })).rejects.toMatchObject({
    code: "protocol",
  });
});
