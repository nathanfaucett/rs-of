import { readFile } from "node:fs/promises";
import { Database, JsSqlSyncTransport, SqlHistoryRole } from "@ofsdk/sql";
import { IDBObjectStore, indexedDB } from "fake-indexeddb";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { initSync } from "../../sql/pkg/ofdb_wasm.js";
import {
  attach,
  frame,
  MAX_FRAME_BYTES,
  owner,
  response,
  unframe,
} from "../../storage-sync-client/src/protocol";
import fixtures from "../../storage-sync-client/src/wire-fixtures.json";
import {
  activateSqlSync,
  BrowserSyncSDK,
  createSqlFirstUpload,
  createSqlMerge,
  createSqlResourceSync,
  createSqlRestore,
  encodeSqlSyncBinding,
  readSqlSyncBinding,
  sqlSyncNamespace,
  startSqlResourceSync,
} from "../src/browser";
import type { SyncConfig, SyncSDK } from "../src/core";
import { NodeSyncSDK } from "../src/node";

initSync({
  module: await readFile(new URL("../../sql/pkg/ofdb_wasm_bg.wasm", import.meta.url)),
});

const bytes = (hex: string) =>
  Uint8Array.from(hex.match(/../g) ?? [], (value) => Number.parseInt(value, 16));

class StalledSocket extends EventTarget {
  static latest: StalledSocket;
  static instances: StalledSocket[] = [];
  readonly url: string;
  binaryType = "blob";
  readyState = 0;
  closeCount = 0;
  sent: Uint8Array[] = [];

  constructor(url: string) {
    super();
    this.url = url;
    StalledSocket.latest = this;
    StalledSocket.instances.push(this);
    queueMicrotask(() => {
      this.readyState = 1;
      this.dispatchEvent(new Event("open"));
    });
  }

  send(data: Uint8Array) {
    this.sent.push(data);
    if (this.sent.length === 1) this.receiveBytes(data);
    if (this.sent.length === 2) this.receive(fixtures.acceptBidirectional);
  }

  receive(hex: string) {
    this.receiveBytes(bytes(hex));
  }

  receiveBytes(data: Uint8Array) {
    queueMicrotask(() => this.dispatchEvent(new MessageEvent("message", { data: data.buffer })));
  }

  close() {
    if (this.readyState === 3) return;
    this.readyState = 3;
    this.closeCount++;
    this.dispatchEvent(new Event("close"));
  }
}

it("wraps an existing browser SQL database without opening storage or starting sync", async () => {
  vi.stubGlobal("indexedDB", indexedDB);
  const fetch = vi.fn();
  const socket = vi.fn();
  const tokenProvider = vi.fn(() => "storage-token");
  vi.stubGlobal("fetch", fetch);
  vi.stubGlobal("WebSocket", socket);
  const database = await Database.open("existing-local-database");
  const client = database.client();
  const open = vi.spyOn(indexedDB, "open");
  try {
    await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY, value TEXT)");
    await client.executeRaw("INSERT INTO items (value) VALUES ('local data')");
    const identity = {
      storeId: "11111111-1111-1111-1111-111111111111",
      replicaId: "22222222-2222-2222-2222-222222222222",
      creationEpoch: 0n,
      schemaFingerprint: new Uint8Array(32),
    };
    const handle = createSqlResourceSync(database, identity, {
      mode: "established",
      storageApiUrl: "https://node.test/storage",
      tokenProvider,
    });
    await handle.close();
    const localClient = database.client();
    try {
      await expect(localClient.executeRaw("SELECT value FROM items")).resolves.toMatchObject([
        { rows: [[{ type: "text", value: "local data" }]] },
      ]);
    } finally {
      localClient.close();
    }
    expect(open).not.toHaveBeenCalled();
    expect(fetch).not.toHaveBeenCalled();
    expect(tokenProvider).not.toHaveBeenCalled();
    expect(socket).not.toHaveBeenCalled();
  } finally {
    open.mockRestore();
    client.close();
    database.close();
    vi.unstubAllGlobals();
  }
});

it("keeps the original destination and token provider when caller inputs change", async () => {
  vi.stubGlobal("indexedDB", indexedDB);
  vi.stubGlobal(
    "WebSocket",
    class extends StalledSocket {
      override receive() {
        super.receive(fixtures.rejected);
      }
    }
  );
  const database = await Database.open("original-sync-destination");
  try {
    const identity = {
      storeId: "11111111-1111-1111-1111-111111111111",
      replicaId: "22222222-2222-2222-2222-222222222222",
      creationEpoch: 300n,
      schemaFingerprint: new Uint8Array(32).fill(0x33),
    };
    const options = {
      storageApiUrl: "https://node.test/storage",
      tokenProvider: () => "idp-token-é",
    };
    const handle = createSqlResourceSync(database, identity, { ...options, mode: "established" });
    identity.storeId = "44444444-4444-4444-4444-444444444444";
    identity.replicaId = "55555555-5555-5555-5555-555555555555";
    identity.creationEpoch = 1n;
    identity.schemaFingerprint.fill(0xff);
    options.storageApiUrl = "https://other.test/storage";
    options.tokenProvider = () => "different-token";

    try {
      await expect(handle.sync()).rejects.toThrow("Sync attach rejected");
      const { sent, url } = StalledSocket.latest;
      expect(url).toBe("wss://node.test/storage/sync/ws");
      expect(sent).toEqual([bytes(fixtures.hello), bytes(fixtures.attachBidirectional)]);
    } finally {
      await handle.close();
    }
  } finally {
    database.close();
    vi.unstubAllGlobals();
  }
});

it("cancels a scheduled exchange waiting for the owner's lock without requesting a token", async () => {
  vi.stubGlobal("indexedDB", indexedDB);
  const database = await Database.open("scheduled-exchange-lock");
  const tokenProvider = vi.fn(() => "must not be used");
  let entered: () => void = () => {};
  const waiting = new Promise<void>((resolve) => {
    entered = resolve;
  });
  let cancelled = false;
  const sync = startSqlResourceSync(
    database,
    {
      storeId: "11111111-1111-1111-1111-111111111111",
      replicaId: "22222222-2222-2222-2222-222222222222",
      creationEpoch: 0n,
      schemaFingerprint: new Uint8Array(32),
    },
    {
      storageApiUrl: "https://node.test/storage",
      tokenProvider,
      async runExclusive(run, signal) {
        entered();
        await new Promise<void>((resolve) =>
          signal.addEventListener("abort", () => resolve(), { once: true })
        );
        // Even if a scheduler dispatches as cancellation arrives, the exchange must not start.
        try {
          await run();
        } finally {
          cancelled = true;
        }
      },
    }
  );
  try {
    await waiting;
    await sync.close();
    expect(cancelled).toBe(true);
    expect(tokenProvider).not.toHaveBeenCalled();
  } finally {
    await sync.close();
    database.close();
    vi.unstubAllGlobals();
  }
});

it("reviews without network and refuses a denied lookup or unrelated Resource with the same name", async () => {
  vi.stubGlobal("indexedDB", indexedDB);
  const catalog = {
    findSqlDatabaseByCreationKey: vi.fn().mockRejectedValueOnce(new Error("Catalog denied")),
    listSqlDatabases: vi.fn().mockResolvedValue([
      {
        id: "11111111-1111-1111-1111-111111111111",
        name: "Reviewed destination",
      },
    ]),
    ensureDatabase: vi.fn(),
    getStorageToken: vi.fn(),
  };
  vi.stubGlobal("navigator", {
    locks: {
      request: async (_key: string, _options: unknown, run: () => unknown) => run(),
    },
  });
  vi.stubGlobal("localStorage", { getItem: () => null });
  const database = await Database.open("guarded-upload-review");
  const client = database.client();
  try {
    await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY)");
    const context = {
      issuer: "https://node.test/idp",
      storage: "https://node.test/prefix/storage",
      subject: "user",
      application: "application",
      clientId: "oauth-client",
      loginState: "login",
      checkActive: () => true,
    };
    const upload = createSqlFirstUpload(context, catalog, {
      creationKey: "exact-key",
      name: "Reviewed destination",
      databaseName: "guarded-upload-review",
    });
    context.storage = "https://other.test/storage";
    expect(upload.destination).toEqual({
      issuer: "https://node.test/idp",
      storage: "https://node.test/prefix/storage",
      subject: "user",
      application: "application",
      name: "Reviewed destination",
    });
    expect(catalog.findSqlDatabaseByCreationKey).not.toHaveBeenCalled();
    await expect(upload.approve(database)).rejects.toThrow("Catalog denied");
    expect(catalog.findSqlDatabaseByCreationKey).toHaveBeenCalledWith(
      "exact-key",
      expect.any(AbortSignal)
    );
    await expect(upload.approve(database)).rejects.toThrow("another SQL Resource");
    expect(catalog.ensureDatabase).not.toHaveBeenCalled();
    expect(catalog.getStorageToken).not.toHaveBeenCalled();
    await expect(database.initialRestoreTag()).resolves.toBeUndefined();
  } finally {
    client.close();
    database.close();
    vi.unstubAllGlobals();
  }
});

it.each(["pending merge", "foreign upload", "corrupt receipt", "unreadable receipt"])(
  "interlocks SDK operations before contacting Storage: %s",
  async (scenario) => {
    vi.stubGlobal("indexedDB", indexedDB);
    const databaseName = `sdk-interlock-${scenario}`;
    const lock = `${databaseName}:storage-binding`;
    const receiptKey = `${lock}:upload-receipt`;
    const mergeKey = `${lock}:pending-merge`;
    let locked = false;
    let blocked = false;
    let includeOwnedReceipt = false;
    vi.stubGlobal("navigator", {
      locks: {
        async request(key: string, _options: unknown, run: () => unknown) {
          if (key !== lock) return run();
          locked = true;
          try {
            return await run();
          } finally {
            locked = false;
          }
        },
      },
    });
    const context = {
      issuer: "https://node.test/idp",
      storage: "https://node.test/storage",
      application: "app",
      subject: "user",
      clientId: "client",
      loginState: "login",
      checkActive: () => true,
    };
    const id = "11111111-1111-1111-1111-111111111111";
    const binding = {
      namespace: sqlSyncNamespace(context),
      id,
      confirmationId: "receipt",
      verification: [] as [],
    };
    const settings = { databaseName, creationKey: "key", name: "label" };
    const catalog = {
      findSqlDatabaseByCreationKey: vi.fn(async () => ({ id })),
      listSqlDatabases: vi.fn(async () => [{ id }]),
      ensureDatabase: vi.fn(),
      getStorageToken: vi.fn(),
    };
    const merge = createSqlMerge(context, catalog, { ...settings, records: [], validate: vi.fn() });
    const restore = createSqlRestore(context, catalog, settings);
    const upload = createSqlFirstUpload(context, catalog, settings);
    const receipt =
      scenario === "corrupt receipt"
        ? "{"
        : JSON.stringify({
            binding,
            loginState: "previous-login",
            clientId: context.clientId,
            creationKey: settings.creationKey,
          });
    const getItem = vi.fn((key: string) => {
      if (!blocked) return null;
      expect(locked).toBe(true);
      if (scenario === "pending merge") {
        if (key === receiptKey && includeOwnedReceipt)
          return JSON.stringify({
            binding,
            loginState: context.loginState,
            clientId: context.clientId,
            creationKey: settings.creationKey,
          });
        return key === mergeKey
          ? JSON.stringify({
              namespace: binding.namespace,
              id,
              operation: id,
              loginState: "previous-login",
              clientId: context.clientId,
              creationKey: settings.creationKey,
              local: "0".repeat(64),
              remote: "1".repeat(64),
              candidate: "2".repeat(64),
              committed: false,
            })
          : null;
      }
      if (key !== receiptKey) return null;
      if (scenario === "unreadable receipt") throw new DOMException("test", "SecurityError");
      return receipt;
    });
    const removeItem = vi.fn();
    vi.stubGlobal("localStorage", { getItem, removeItem });
    const writes = supportBindingWrites();
    const database = await Database.open(databaseName);
    const client = database.client();
    try {
      const review = await restore.review();
      if (!review) throw new Error("Expected restore review");
      catalog.findSqlDatabaseByCreationKey.mockClear();
      blocked = true;
      await expect(review.approve(database)).rejects.toThrow(/pending|receipt/i);
      await expect(restore.review()).rejects.toThrow(/pending|receipt/i);
      await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY)");
      await expect(upload.approve(database)).rejects.toThrow(/pending|receipt/i);
      includeOwnedReceipt = true;
      await expect(upload.retrySave(database)).rejects.toThrow(
        scenario === "pending merge"
          ? "Resolve the pending merge first"
          : /receipt|no verified upload/i
      );
      includeOwnedReceipt = false;
      await expect(readSqlSyncBinding(database)).resolves.toBeUndefined();
      await expect(merge.review(database)).rejects.toThrow(/pending|receipt/i);
      expect(
        await database.replaceInitialRestoreTag(
          undefined,
          encodeSqlSyncBinding({ ...binding, confirmationId: "already-bound" })
        )
      ).toBe(true);
      const sync = await activateSqlSync(database, context, catalog);
      try {
        await expect(sync.sync()).rejects.toThrow(/pending|receipt/i);
      } finally {
        await sync.close();
      }
      expect(catalog.findSqlDatabaseByCreationKey).not.toHaveBeenCalled();
      expect(catalog.listSqlDatabases).not.toHaveBeenCalled();
      expect(catalog.ensureDatabase).not.toHaveBeenCalled();
      expect(catalog.getStorageToken).not.toHaveBeenCalled();
      await upload.clearReceipt();
      expect(removeItem).not.toHaveBeenCalled();
    } finally {
      client.close();
      database.close();
      writes.mockRestore();
      vi.unstubAllGlobals();
    }
  }
);

function supportBindingWrites(failWrite: (name: string) => boolean = () => false) {
  const put = IDBObjectStore.prototype.put;
  return vi.spyOn(IDBObjectStore.prototype, "put").mockImplementation(function (
    this: IDBObjectStore,
    value,
    key
  ) {
    if (Array.isArray(key) && key[0] === "ofdb:local:initial-restore") {
      if (failWrite(this.transaction.db.name)) {
        throw new DOMException("Injected write failure", "QuotaExceededError");
      }
      // fake-indexeddb accepts an empty ArrayBuffer but misclassifies an empty view as detached.
      return put.call(this, value, [key[0], new ArrayBuffer(0)]);
    }
    return put.call(this, value, key);
  });
}

it("resumes only a valid binding for the exact verified destination after reopening", async () => {
  vi.stubGlobal("indexedDB", indexedDB);
  vi.stubGlobal("navigator", {
    locks: {
      request: async (_key: string, _options: unknown, run: () => unknown) => run(),
    },
  });
  const bindingWrite = supportBindingWrites();
  const name = "established-binding-reopen";
  const context = {
    issuer: "https://node.test/idp",
    storage: "https://node.test/prefix/storage",
    application: "app",
    subject: "user",
    clientId: "new-oauth-client",
    loginState: "new-login",
    checkActive: () => true,
  };
  const tag = encodeSqlSyncBinding({
    namespace: sqlSyncNamespace(context),
    id: "11111111-1111-1111-1111-111111111111",
    confirmationId: "confirmed-upload",
    verification: [],
  });
  const storage = {
    getStorageToken: vi.fn().mockRejectedValue(new Error("Storage denied")),
  };
  const database = await Database.open(name);
  await database.replaceInitialRestoreTag(undefined, tag);
  database.close();
  const reopened = await Database.open(name);
  try {
    await readSqlSyncBinding(reopened);
    expect(storage.getStorageToken).not.toHaveBeenCalled();
    for (const key of ["issuer", "storage", "application", "subject"] as const) {
      await expect(
        activateSqlSync(reopened, { ...context, [key]: "other" }, storage)
      ).rejects.toThrow("another account or Installation");
    }
    const malformed = new TextEncoder().encode('{"version":1}');
    expect(await reopened.replaceInitialRestoreTag(tag, malformed)).toBe(true);
    await expect(activateSqlSync(reopened, context, storage)).rejects.toThrow(
      "Invalid local Storage binding"
    );
    expect(storage.getStorageToken).not.toHaveBeenCalled();
    const unsupported = new TextEncoder().encode(
      JSON.stringify({ ...JSON.parse(new TextDecoder().decode(tag)), verification: ["vault"] })
    );
    expect(await reopened.replaceInitialRestoreTag(malformed, unsupported)).toBe(true);
    await expect(readSqlSyncBinding(reopened)).rejects.toThrow("Invalid local Storage binding");
    expect(await reopened.initialRestoreTag()).toEqual(unsupported);
    expect(storage.getStorageToken).not.toHaveBeenCalled();
    expect(await reopened.replaceInitialRestoreTag(unsupported, tag)).toBe(true);
    let current = true;
    const extra = {
      storageApiUrl: "https://other.test/storage",
      checkActive: () => true,
      localTag: Uint8Array.of(42),
    };
    vi.stubGlobal("localStorage", { getItem: () => null });
    vi.stubGlobal("WebSocket", StalledSocket);
    storage.getStorageToken.mockResolvedValueOnce("verified-token");
    const sync = await activateSqlSync(
      reopened,
      { ...context, checkActive: () => current },
      storage,
      {
        ...extra,
        onStatus: ({ status }) => {
          if (status === "syncing" && !current) storage.getStorageToken.mockClear();
        },
      }
    );
    try {
      const initial = sync.sync();
      void initial.catch(() => {});
      await vi.waitFor(() => expect(StalledSocket.latest.sent.length).toBeGreaterThan(2));
      expect(StalledSocket.latest.url).toBe("wss://node.test/prefix/storage/sync/ws");
      StalledSocket.latest.close();
      await expect(initial).rejects.toThrow();
      expect(storage.getStorageToken).toHaveBeenCalledExactlyOnceWith(
        "storage:sync",
        ["read", "write"],
        expect.any(AbortSignal)
      );
      current = false;
      await expect(sync.sync()).rejects.toMatchObject({ code: "cancelled" });
      expect(storage.getStorageToken).not.toHaveBeenCalled();
      current = true;
      const replacement = encodeSqlSyncBinding({
        namespace: sqlSyncNamespace(context),
        id: "22222222-2222-2222-2222-222222222222",
        confirmationId: "replaced-binding",
        verification: [],
      });
      expect(await reopened.replaceInitialRestoreTag(tag, replacement)).toBe(true);
      await expect(sync.sync()).rejects.toThrow("The Storage binding changed");
      expect(storage.getStorageToken).not.toHaveBeenCalled();
    } finally {
      await sync.close();
    }
  } finally {
    bindingWrite.mockRestore();
    reopened.close();
    vi.unstubAllGlobals();
  }
});

it("serializes activations and cancels a late token when the verified context ends", async () => {
  vi.stubGlobal("localStorage", { getItem: () => null });
  vi.stubGlobal("indexedDB", indexedDB);
  const socket = vi.fn();
  vi.stubGlobal("WebSocket", socket);
  const bindingWrite = supportBindingWrites();
  const database = await Database.open("established-binding-race");
  const context = {
    issuer: "https://node.test/idp",
    storage: "https://node.test/storage",
    application: "app",
    subject: "user",
    clientId: "client",
    loginState: "login",
    checkActive: () => true,
  };
  const ended = new AbortController();
  const status = vi.fn();
  let releaseToken!: (value: string) => void;
  const token = new Promise<string>((resolve) => {
    releaseToken = resolve;
  });
  const first = { getStorageToken: vi.fn(() => token) };
  const second = {
    getStorageToken: vi.fn().mockRejectedValue(new Error("Storage denied")),
  };
  let active: Awaited<ReturnType<typeof activateSqlSync>> | undefined;
  let queued: typeof active;
  try {
    const tag = encodeSqlSyncBinding({
      namespace: sqlSyncNamespace(context),
      id: "11111111-1111-1111-1111-111111111111",
      confirmationId: "confirmed-upload",
      verification: [],
    });
    expect(await database.replaceInitialRestoreTag(undefined, tag)).toBe(true);
    active = await activateSqlSync(database, context, first, {
      signal: ended.signal,
      onStatus: status,
    });
    const interrupted = expect(active.sync()).rejects.toMatchObject({
      code: "cancelled",
    });
    await vi.waitFor(() => expect(first.getStorageToken).toHaveBeenCalledOnce());
    queued = await activateSqlSync(database, context, second);
    const retry = expect(queued.sync()).rejects.toThrow("Could not obtain sync access token");
    expect(second.getStorageToken).not.toHaveBeenCalled();
    ended.abort();
    await interrupted;
    await retry;
    expect(second.getStorageToken).toHaveBeenCalledOnce();
    releaseToken("stale-token");
    await active.close();
    expect(socket).not.toHaveBeenCalled();
    expect(status.mock.calls).toEqual([[{ status: "syncing" }]]);
    const local = database.client();
    try {
      await local.executeRaw("CREATE TABLE detached (id UUID PRIMARY KEY)");
    } finally {
      local.close();
    }
    expect(first.getStorageToken).toHaveBeenCalledOnce();
    await expect(readSqlSyncBinding(database)).resolves.toMatchObject({
      confirmationId: "confirmed-upload",
    });
  } finally {
    await Promise.all([active?.close(), queued?.close()]);
    database.close();
    bindingWrite.mockRestore();
    vi.unstubAllGlobals();
  }
});

it("does not connect or guess another Resource when the merge key is absent", async () => {
  vi.stubGlobal("indexedDB", indexedDB);
  vi.stubGlobal("localStorage", { getItem: () => null });
  vi.stubGlobal("navigator", {
    locks: { request: (_key: string, _options: unknown, run: () => unknown) => run() },
  });
  const database = await Database.open("merge-catalog");
  const catalog = {
    findSqlDatabaseByCreationKey: vi.fn(async () => undefined),
    getStorageToken: vi.fn(),
  };
  try {
    const merge = createSqlMerge(
      {
        issuer: "https://node.test/idp",
        storage: "https://node.test/prefix/storage",
        subject: "user",
        application: "application",
        clientId: "oauth-client",
        loginState: "login",
        checkActive: () => true,
      },
      catalog,
      { creationKey: "exact-key", databaseName: "merge-catalog", records: [], validate: vi.fn() }
    );
    expect(catalog.findSqlDatabaseByCreationKey).not.toHaveBeenCalled();
    await expect(merge.review(database)).resolves.toBeUndefined();
    expect(catalog.findSqlDatabaseByCreationKey).toHaveBeenCalledExactlyOnceWith(
      "exact-key",
      undefined
    );
    expect(catalog.getStorageToken).not.toHaveBeenCalled();
    expect(await readSqlSyncBinding(database)).toBeUndefined();
  } finally {
    database.close();
    vi.unstubAllGlobals();
  }
});

it.each([
  "lost receipt",
  "receipt absent",
  "interrupted before compare",
  "edit during compare handshake",
  "failed local save",
] as const)("keeps one reviewed operation through reload and %s", async (fault) => {
  const metadata = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => metadata.get(key) ?? null,
    setItem: (key: string, value: string) => metadata.set(key, value),
    removeItem: (key: string) => metadata.delete(key),
  });
  vi.stubGlobal("navigator", {
    locks: { request: async (_key: string, _options: unknown, run: () => unknown) => run() },
  });
  vi.stubGlobal("indexedDB", indexedDB);
  const databaseName = `sdk-merge-${fault}`;
  let local = await Database.open(databaseName);
  const remote = await Database.inMemory();
  const compared = await Database.inMemory();
  let stale: Database | undefined;
  let failLocal = fault === "failed local save";
  const writes = supportBindingWrites((name) => {
    if (!failLocal || name !== `ofdb:sql:${databaseName}`) return false;
    failLocal = false;
    return true;
  });
  const storeId = "11111111-1111-1111-1111-111111111111";
  const catalog = {
    findSqlDatabaseByCreationKey: vi.fn(async () => ({ id: storeId, name: "Owner label" })),
    getStorageToken: vi.fn(async () => "scoped-storage-token"),
  };
  const context = {
    issuer: "https://node.test/idp",
    storage: "https://node.test/prefix/storage",
    subject: "user",
    application: "application",
    clientId: "oauth-client",
    loginState: "login",
    checkActive: () => true,
  };
  const values = async (db: Database) => {
    const client = db.client();
    try {
      return await client.execute("SELECT value FROM items ORDER BY value", ({ value }) =>
        value?.type === "text" ? value.value : undefined
      );
    } finally {
      client.close();
    }
  };
  const validate = vi.fn(values);
  const settings = {
    databaseName,
    creationKey: "key",
    records: [{ table: "items", identity: "id", envelope: ["value"] }],
    validate,
  };
  const newMerge = (changes: Partial<typeof context> = {}) =>
    createSqlMerge({ ...context, ...changes }, catalog, settings);
  let committed = false;
  const intents: number[] = [];
  const compares: Uint8Array[] = [];
  const outcomes: Uint8Array[] = [];
  let gotHello!: () => void;
  const hello = new Promise<void>((resolve) => {
    gotHello = resolve;
  });
  let releaseCompare: (() => void) | undefined;
  let compareFrames = 0;
  vi.stubGlobal(
    "WebSocket",
    class extends StalledSocket {
      private readonly inbox = new TransformStream<Uint8Array, Uint8Array>();
      private readonly writer = this.inbox.writable.getWriter();
      override send(data: Uint8Array) {
        if (this.sent.length === 0) {
          super.send(data);
          return;
        }
        this.sent.push(data);
        const payload = unframe(data.slice().buffer, MAX_FRAME_BYTES);
        if (this.sent.length !== 2) {
          const message = response(payload);
          if (message.type !== "owner") throw new Error("Expected SQL owner data");
          if (this.sent[1]?.[6] === 11) compareFrames++;
          void this.writer.write(message.data).catch(() => {});
          return;
        }
        const intent = payload[0];
        if (intent === undefined) throw new Error("Missing sync intent");
        intents.push(intent);
        const tuple = payload.slice(-81);
        if (intent === 13 || intent === 15) {
          outcomes.push(tuple);
          this.receive(fixtures.acceptBidirectional);
          this.receive(
            intent === 13
              ? committed
                ? fixtures.publicationFound
                : fixtures.publicationNotFound
              : committed
                ? fixtures.resolutionPublished
                : fixtures.resolutionCancelled
          );
          return;
        }
        if (intent === 11) {
          compares.push(tuple);
          if (
            (fault === "receipt absent" || fault === "interrupted before compare") &&
            compares.length === 1
          ) {
            this.close();
            return;
          }
        } else if (intent !== 9) throw new Error(`Unexpected sync intent ${intent}`);
        this.receive(intent === 9 ? fixtures.acceptPull : fixtures.acceptBidirectional);
        const reader = this.inbox.readable.getReader();
        const stage = intent === 9 ? remote : compared;
        void stage
          .synchronizeHistory(
            new JsSqlSyncTransport({
              send: async (payload: Uint8Array) => {
                if (intent === 11 && fault === "edit during compare handshake" && !releaseCompare) {
                  await new Promise<void>((resolve) => {
                    releaseCompare = resolve;
                    gotHello();
                  });
                }
                this.receiveBytes(frame(owner(payload)));
              },
              receive: async () => {
                const { value } = await reader.read();
                if (!value) throw new Error("Test socket closed");
                return value;
              },
            }),
            SqlHistoryRole.Responder
          )
          .then(async () => {
            if (intent === 9) {
              const message = unframe(bytes(fixtures.snapshotRevision).buffer, MAX_FRAME_BYTES);
              message.set(await remote.historyRevision(), 1);
              this.receiveBytes(frame(message));
            } else {
              committed = true;
              const message = unframe(bytes(fixtures.comparePublished).buffer, MAX_FRAME_BYTES);
              message.set(tuple, 1);
              if (fault === "lost receipt") this.close();
              else this.receiveBytes(frame(message));
            }
          })
          .catch(() => this.close());
      }
      override close() {
        super.close();
        void this.writer.abort().catch(() => {});
      }
    }
  );
  try {
    for (const [db, value] of [
      [local, "local"],
      [remote, "remote"],
    ] as const) {
      const client = db.client();
      try {
        await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY, value TEXT)");
        await client.executeRaw("INSERT INTO items (value) VALUES (?)", [{ type: "text", value }]);
      } finally {
        client.close();
      }
    }
    if (fault === "interrupted before compare") {
      const client = local.client();
      try {
        await client.executeRaw("INSERT INTO items (value) VALUES ('later deleted')");
        stale = await local.stageHistory(local, settings.records);
        expect(await values(stale)).toContain("later deleted");
        await client.executeRaw("DELETE FROM items WHERE value = 'later deleted'");
      } finally {
        client.close();
      }
    }
    const merge = newMerge();
    const review = await merge.review(local);
    if (!review) throw new Error("Expected merge review");
    expect(review.destination).toEqual({
      issuer: context.issuer,
      storage: context.storage,
      subject: "user",
      application: "application",
      name: "Owner label",
    });
    await expect(validate.mock.results[0]?.value).resolves.toEqual(["remote"]);
    await expect(validate.mock.results[1]?.value).resolves.toEqual(["local", "remote"]);
    review.decline();
    await expect(review.approve(local)).rejects.toThrow("Review the merge again");
    expect(intents).toEqual([9]);
    expect(await values(local)).toEqual(["local"]);
    expect(await values(remote)).toEqual(["remote"]);

    const approved = await merge.review(local);
    if (!approved) throw new Error("Expected merge approval");
    if (fault === "edit during compare handshake") {
      const approval = approved.approve(local);
      const rejected = expect(approval).rejects.toThrow("Local history changed");
      await hello;
      const other = await Database.open(databaseName);
      const client = other.client();
      try {
        await client.executeRaw("INSERT INTO items (value) VALUES ('concurrent edit')");
      } finally {
        client.close();
        other.close();
        releaseCompare?.();
      }
      await rejected;
      expect(compareFrames).toBe(1); // SQL Hello only, no candidate manifest or data.
      expect(committed).toBe(false);
      expect(await values(local)).toEqual(["concurrent edit", "local"]);
      expect(await readSqlSyncBinding(local)).toBeUndefined();
      await expect(newMerge({ loginState: "fresh" }).resolve(local)).resolves.toBe(false);
      return;
    }
    await expect(approved.approve(local)).rejects.toThrow();
    expect(await values(local)).toEqual(["local"]);
    expect(await readSqlSyncBinding(local)).toBeUndefined();
    local.close();
    local = await Database.open(databaseName);
    const fresh = newMerge({ loginState: "fresh" });
    expect(fresh.pending()).toMatchObject({
      canRetry: false,
      committed: fault === "failed local save",
    });
    expect(newMerge({ subject: "other" }).pending()).toEqual({ status: "merge-different-account" });
    await expect(fresh.retry(local)).rejects.toThrow("cannot retry");
    await expect(fresh.review(local)).rejects.toThrow("Resolve the pending merge first");
    expect(intents).toEqual([9, 9, 9, 11]);
    const [record] = metadata.entries();
    if (!record) throw new Error("Missing pending merge metadata");
    const [key, raw] = record;
    metadata.set(key, JSON.stringify({ ...JSON.parse(raw), version: 1 }));
    await expect(newMerge().review(local)).rejects.toThrow("Invalid pending merge");
    expect(intents).toEqual([9, 9, 9, 11]);
    metadata.set(key, raw);
    if (fault === "receipt absent") {
      await expect(fresh.resolve(local)).resolves.toBe(false);
      expect(intents).toEqual([9, 9, 9, 11, 15]);
      expect(fresh.pending()).toBeUndefined();
      expect(await values(local)).toEqual(["local"]);
      expect(committed).toBe(false);
    } else {
      await expect(newMerge().retry(local)).resolves.toBeUndefined();
      const replay = fault === "interrupted before compare";
      expect(intents).toEqual(replay ? [9, 9, 9, 11, 13, 9, 11] : [9, 9, 9, 11, 13]);
      if (replay) expect(compares[1]).toEqual(compares[0]);
      expect(await values(local)).toEqual(["local", "remote"]);
      expect(await values(compared)).toEqual(["local", "remote"]);
      if (stale) {
        for (const owner of [local, compared]) {
          const replayed = await owner.stageHistory(stale, settings.records);
          try {
            expect(await values(replayed)).toEqual(["local", "remote"]);
          } finally {
            replayed.close();
          }
        }
      }
      expect(await readSqlSyncBinding(local)).toMatchObject({ id: storeId });
    }
    expect(outcomes).toEqual([compares[0]]);
  } finally {
    writes.mockRestore();
    local.close();
    remote.close();
    compared.close();
    stale?.close();
    vi.unstubAllGlobals();
  }
});

it("reviews only the captured creation key and distinguishes errors from absence", async () => {
  vi.stubGlobal("localStorage", { getItem: () => null });
  vi.stubGlobal("navigator", {
    locks: { request: (_key: string, _options: unknown, run: () => unknown) => run() },
  });
  const catalog = {
    findSqlDatabaseByCreationKey: vi
      .fn()
      .mockRejectedValueOnce(new Error("Catalog denied"))
      .mockResolvedValueOnce(undefined)
      .mockResolvedValue({
        id: "11111111-1111-1111-1111-111111111111",
        name: "Owner label",
      }),
    getStorageToken: vi.fn(),
  };
  let active = true;
  const context = {
    issuer: "https://node.test/idp",
    storage: "https://node.test/prefix/storage",
    subject: "user",
    application: "application",
    clientId: "oauth-client",
    loginState: "login",
    checkActive: () => active,
  };
  const restore = createSqlRestore(context, catalog, {
    creationKey: "exact-key",
    databaseName: "restore",
  });
  context.storage = "https://other.test/storage";
  expect(catalog.findSqlDatabaseByCreationKey).not.toHaveBeenCalled();
  await expect(restore.review()).rejects.toThrow("Catalog denied");
  await expect(restore.review()).resolves.toBeUndefined();
  await expect(restore.review()).resolves.toMatchObject({
    destination: {
      issuer: "https://node.test/idp",
      storage: "https://node.test/prefix/storage",
      subject: "user",
      application: "application",
      name: "Owner label",
    },
  });
  active = false;
  await expect(restore.review()).rejects.toThrow("Sign-in session ended");
  expect(catalog.findSqlDatabaseByCreationKey.mock.calls.map(([key]) => key)).toEqual([
    "exact-key",
    "exact-key",
    "exact-key",
  ]);
  expect(catalog.getStorageToken).not.toHaveBeenCalled();
  vi.unstubAllGlobals();
});

it.each([
  ["changed Resource", "The remote Resource changed"],
  ["dropped schema", "this browser has local history"],
  ["wrong grant", "Storage did not grant a read-only restore"],
] as const)("restore refuses %s without saving history or a binding", async (scenario, error) => {
  vi.stubGlobal("indexedDB", indexedDB);
  vi.stubGlobal("navigator", {
    locks: {
      request: async (_key: string, _options: unknown, run: () => unknown) => run(),
    },
  });
  StalledSocket.instances = [];
  vi.stubGlobal("WebSocket", StalledSocket);
  vi.stubGlobal("localStorage", { getItem: () => null });
  const databaseName = `sdk-restore-${scenario}`;
  const database = await Database.open(databaseName);
  const client = database.client();
  try {
    const catalog = {
      findSqlDatabaseByCreationKey: vi.fn().mockResolvedValue({
        id: "11111111-1111-1111-1111-111111111111",
      }),
      getStorageToken: vi.fn().mockResolvedValue("read-only-token"),
    };
    const restore = createSqlRestore(
      {
        issuer: "https://node.test/idp",
        storage: "https://node.test/prefix/storage",
        subject: "user",
        application: "application",
        clientId: "oauth-client",
        loginState: "login",
        checkActive: () => true,
      },
      catalog,
      { creationKey: "exact-key", databaseName }
    );
    const review = await restore.review();
    if (!review) throw new Error("Expected a keyed restore review");
    if (scenario === "dropped schema") {
      await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY)");
      await client.executeRaw("DROP TABLE items");
    }
    if (scenario === "changed Resource")
      catalog.findSqlDatabaseByCreationKey.mockResolvedValueOnce({
        id: "22222222-2222-2222-2222-222222222222",
      });
    const before = await database.historyRevision();
    await expect(review.approve(database)).rejects.toThrow(error);
    await expect(database.historyRevision()).resolves.toEqual(before);
    await expect(readSqlSyncBinding(database)).resolves.toBeUndefined();
    if (scenario === "wrong grant") {
      expect(catalog.getStorageToken).toHaveBeenCalledExactlyOnceWith(
        "storage:sync",
        ["read"],
        expect.any(AbortSignal)
      );
      expect(StalledSocket.instances.map((socket) => socket.sent.length)).toEqual([2]);
    } else {
      expect(catalog.getStorageToken).not.toHaveBeenCalled();
      expect(StalledSocket.instances).toEqual([]);
    }
  } finally {
    client.close();
    database.close();
    vi.unstubAllGlobals();
  }
});

const config = (): SyncConfig => ({
  apiUrl: "https://node.test/storage",
  clientId: "01a22309-c40d-7a69-be00-aafa0eda997c",
  userId: "user",
  getToken: async () => "user-token",
  getStorageToken: async () => "storage-token",
});

async function createHandle(kind: "browser" | "node") {
  const fetch = vi.fn(async (input: unknown) => {
    const url = String(input);
    if (url.includes("/databases")) {
      return Response.json({
        id: "11111111-1111-1111-1111-111111111111",
        name: "lifecycle",
      });
    }
    return Response.json({ access_token: "storage-token" });
  });
  vi.stubGlobal("fetch", fetch);
  vi.stubGlobal("WebSocket", StalledSocket);
  const sdk: SyncSDK =
    kind === "browser" ? new BrowserSyncSDK(config()) : new NodeSyncSDK(config());
  const handle = await sdk.sql.create("lifecycle");
  return { sdk, handle };
}

async function flush() {
  for (let index = 0; index < 100; index++) {
    await vi.advanceTimersByTimeAsync(10);
    if (StalledSocket.latest.sent.length >= 3) return;
  }
  throw new Error("v7 exchange did not start");
}

describe.each(["browser", "node"] as const)("%s SQL sync lifecycle", (kind) => {
  beforeEach(() => {
    StalledSocket.instances = [];
    vi.stubGlobal("indexedDB", indexedDB);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("closes a stalled receive after the inactivity deadline", async () => {
    const { sdk, handle } = await createHandle(kind);
    vi.useFakeTimers();
    const states: string[] = [];
    handle.state$.subscribe((state) => states.push(state.status));
    const outcome = handle.sync().then(
      () => "unexpected success",
      (error: unknown) => String(error)
    );
    await flush();
    const socket = StalledSocket.latest;
    expect(socket.sent.length).toBeGreaterThanOrEqual(3);
    await vi.advanceTimersByTimeAsync(30_000);
    const result = await Promise.race([outcome, Promise.resolve("pending")]);
    socket.close();
    const settled = await outcome;
    await handle.close();
    await sdk.close();
    expect(result).not.toBe("pending");
    expect(settled).not.toBe("unexpected success");
    expect(socket.readyState).toBe(3);
    expect(states).toContain("error");
    expect(states).not.toContain("synced");
  });

  it("close aborts and awaits active synchronization", async () => {
    const { sdk, handle } = await createHandle(kind);
    vi.useFakeTimers();
    const states: string[] = [];
    handle.state$.subscribe((state) => states.push(state.status));
    const outcome = handle.sync().then(
      () => "unexpected success",
      (error: unknown) => String(error)
    );
    await flush();
    const socket = StalledSocket.latest;
    expect(socket.sent.length).toBeGreaterThanOrEqual(3);
    await handle.close();
    const readyAfterClose = socket.readyState;
    const closeCountAfterClose = socket.closeCount;
    const result = await Promise.race([outcome, Promise.resolve("pending")]);
    socket.close();
    const settled = await outcome;
    await sdk.close();
    expect(readyAfterClose).toBe(3);
    expect(closeCountAfterClose).toBe(1);
    expect(result).not.toBe("pending");
    expect(settled).not.toBe("unexpected success");
    expect(states).toContain("error");
    expect(states).not.toContain("synced");
  });

  it("does not attach after close during lifecycle initialization", async () => {
    const { sdk, handle } = await createHandle(kind);
    vi.useFakeTimers();
    const outcome = handle.sync().then(
      () => "unexpected success",
      (error: unknown) => String(error)
    );
    await handle.close();
    await vi.advanceTimersByTimeAsync(0);
    const sockets = [...StalledSocket.instances];
    const states = sockets.map((socket) => ({
      readyState: socket.readyState,
      closeCount: socket.closeCount,
    }));
    for (const socket of sockets) socket.close();
    const result = await outcome;
    await sdk.close();
    expect(sockets.length).toBeLessThanOrEqual(1);
    for (const state of states) {
      expect(state).toEqual({ readyState: 3, closeCount: 1 });
    }
    expect(result).not.toBe("unexpected success");
  });

  it("deduplicates concurrent sync initialization and closes the shared session", async () => {
    const { sdk, handle } = await createHandle(kind);
    vi.useFakeTimers();
    const first = handle.sync();
    const second = handle.sync();
    const outcomes = Promise.allSettled([first, second]);
    await flush();
    const sockets = [...StalledSocket.instances];
    for (const socket of sockets) socket.close();
    const results = await outcomes;
    await handle.close();
    await sdk.close();
    expect(sockets).toHaveLength(1);
    expect(sockets[0]?.closeCount).toBe(1);
    expect(results.map((result) => result.status)).toEqual(["rejected", "rejected"]);
  });
});

it.each([
  "published",
  "published then closed",
  "lost receipt",
  "destination has history",
  "failed local save",
  "cancelled",
  "cancelled at local save",
] as const)("first upload on the already-open database: %s", async (result) => {
  vi.stubGlobal("indexedDB", indexedDB);
  const source = await Database.open(`sdk-first-upload-source-${result}`);
  const stage = await Database.open(`sdk-first-upload-stage-${result}`);
  const local = source.client();
  const staged = stage.client();
  const open = vi.spyOn(indexedDB, "open");
  let failBindingWrite = result === "failed local save";
  const bindingWrite = supportBindingWrites(() => {
    const fail = failBindingWrite;
    failBindingWrite = false;
    return fail;
  });
  let finishExchange!: () => void;
  let failExchange!: (reason: unknown) => void;
  const stagedExchange = new Promise<void>((resolve, reject) => {
    finishExchange = resolve;
    failExchange = reject;
  });
  let attempts = 0;
  vi.stubGlobal(
    "WebSocket",
    class extends StalledSocket {
      private readonly attempt = ++attempts;
      private readonly inbox = new TransformStream<Uint8Array, Uint8Array>();
      private readonly writer = this.inbox.writable.getWriter();

      override send(data: Uint8Array) {
        if (this.attempt > 1 && this.sent.length === 1) {
          this.sent.push(data);
          this.receive(fixtures.destinationHasHistory);
          return;
        }
        super.send(data);
        if (this.sent.length === 2) {
          const reader = this.inbox.readable.getReader();
          void stage
            .synchronizeHistory(
              new JsSqlSyncTransport({
                send: async (payload: Uint8Array) => this.receiveBytes(frame(owner(payload))),
                receive: async () => {
                  const { value } = await reader.read();
                  if (!value) throw new Error("Test socket closed");
                  return value;
                },
              }),
              SqlHistoryRole.Responder
            )
            .then(finishExchange, failExchange);
        } else if (this.sent.length > 2) {
          const message = response(unframe(data.slice().buffer, MAX_FRAME_BYTES));
          if (message.type !== "owner") throw new Error("Expected SQL owner data");
          void this.writer.write(message.data).catch(() => {});
        }
      }

      override close() {
        super.close();
        void this.writer.abort().catch(() => {});
      }
    }
  );
  try {
    await local.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY, value TEXT)");
    await local.executeRaw("INSERT INTO items (value) VALUES ('local data')");
    const identity = {
      storeId: "11111111-1111-1111-1111-111111111111",
      replicaId: "22222222-2222-2222-2222-222222222222",
      creationEpoch: 300n,
      schemaFingerprint: new Uint8Array(32).fill(0x33),
    };
    const options = {
      storageApiUrl: "https://node.test/storage",
      tokenProvider: () => "idp-token-é",
      mode: "first-upload" as const,
    };
    const controller = new AbortController();
    const lowLevel = result === "published then closed";
    const sync = lowLevel ? createSqlResourceSync(source, identity, options) : undefined;
    const metadata = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => metadata.get(key) ?? null,
      setItem: (key: string, value: string) => metadata.set(key, value),
      removeItem: (key: string) => metadata.delete(key),
    });
    let tail = Promise.resolve<unknown>(undefined);
    vi.stubGlobal("navigator", {
      locks: {
        request(key: string, { signal }: { signal?: AbortSignal }, run: () => unknown) {
          if (key !== `${source.storageName}:storage-binding`) return run();
          const result = tail.then(() => {
            signal?.throwIfAborted();
            return run();
          });
          tail = result.catch(() => {});
          return result;
        },
      },
    });
    const resource = { id: identity.storeId, name: "owner label" };
    let registered = false;
    const catalog = {
      findSqlDatabaseByCreationKey: vi.fn(async () => (registered ? resource : undefined)),
      listSqlDatabases: vi.fn(async () => (registered ? [resource] : [])),
      ensureDatabase: vi.fn(async () => {
        registered = true;
        return resource;
      }),
      getStorageToken: vi.fn(async () => "idp-token-é"),
    };
    const context = {
      issuer: "https://node.test/idp",
      storage: options.storageApiUrl,
      application: "app",
      subject: "user",
      clientId: "oauth-client",
      loginState: "original-login",
      checkActive: () => !controller.signal.aborted,
    };
    const settings = {
      creationKey: "key",
      name: "label",
      databaseName: `sdk-first-upload-source-${result}`,
    };
    const upload = createSqlFirstUpload(context, catalog, settings);
    const uuid = vi
      .spyOn(crypto, "randomUUID")
      .mockReturnValue("22222222-2222-2222-2222-222222222222");
    const guardedAttach = lowLevel
      ? bytes(fixtures.firstUpload)
      : frame(
          attach(
            {
              ...identity,
              creationEpoch: 0n,
              schemaFingerprint: new Uint8Array(32),
            },
            "idp-token-é",
            "Bidirectional",
            7
          )
        );
    try {
      const pending = sync ? sync.sync() : upload.approve(source, controller.signal);
      const competing = result === "published" ? upload.approve(source) : undefined;
      const onSuccess = vi.fn();
      void competing?.catch(() => {});
      void pending.then(onSuccess, () => {});
      await stagedExchange;
      const socket = StalledSocket.latest;
      expect(socket.url).toBe("wss://node.test/storage/sync/ws");
      expect(socket.sent[1]).toEqual(guardedAttach);
      await expect(staged.executeRaw("SELECT value FROM items")).resolves.toMatchObject([
        { rows: [[{ type: "text", value: "local data" }]] },
      ]);
      expect(onSuccess).not.toHaveBeenCalled();
      await expect(readSqlSyncBinding(source)).resolves.toBeUndefined();
      if (result === "failed local save") {
        socket.receive(fixtures.firstUploadPublished);
        await expect(pending).rejects.toThrow("Retry the local save");
        await expect(readSqlSyncBinding(source)).resolves.toBeUndefined();
        const newLogin = createSqlFirstUpload(
          { ...context, loginState: "new-login" },
          catalog,
          settings
        );
        await expect(newLogin.retrySave(source)).rejects.toThrow("no verified upload");
        const originalLogin = createSqlFirstUpload(context, catalog, settings);
        expect(originalLogin.hasPendingSave()).toBe(true);
        await expect(originalLogin.retrySave(stage)).rejects.toThrow("different local database");
        await originalLogin.retrySave(source);
        expect(originalLogin.hasPendingSave()).toBe(false);
      } else if (result === "published" || result === "published then closed") {
        socket.receive(fixtures.firstUploadPublished);
        if (sync) {
          await Promise.resolve(); // Deliver the receipt before cancelling the exchange.
          expect(socket.readyState).toBe(3);
          await sync.close();
        }
        await expect(pending).resolves.toBeUndefined();
        if (competing !== undefined)
          await expect(competing).rejects.toThrow("already has a Storage destination");
      } else if (result === "cancelled at local save") {
        const set = localStorage.setItem;
        vi.spyOn(localStorage, "setItem").mockImplementationOnce((key, value) => {
          set(key, value);
          queueMicrotask(() => controller.abort());
        });
        socket.receive(fixtures.firstUploadPublished);
        await expect(pending).rejects.toMatchObject({ code: "cancelled" });
      } else if (result === "cancelled") {
        controller.abort();
        socket.receive(fixtures.firstUploadPublished);
        await expect(pending).rejects.toMatchObject({ code: "cancelled" });
      } else if (result === "lost receipt") {
        socket.close();
        await expect(pending).rejects.toMatchObject({ code: "transport" });
        expect(upload.hasPendingSave()).toBe(false);
        await expect(upload.approve(source)).rejects.toMatchObject({
          code: "destination-has-history",
        });
        expect(StalledSocket.latest.url).toBe(socket.url);
        expect(StalledSocket.latest.sent).toEqual([socket.sent[0], guardedAttach]);
      } else {
        socket.receive(fixtures.destinationHasHistory);
        await expect(pending).rejects.toMatchObject({
          code: "destination-has-history",
        });
      }
      expect(attempts).toBe(result === "lost receipt" ? 2 : 1);
      if (!lowLevel)
        expect(catalog.ensureDatabase).toHaveBeenCalledExactlyOnceWith(
          { creationKey: "key", name: "label" },
          expect.any(AbortSignal)
        );
      if (result === "published" || result === "failed local save") {
        await expect(readSqlSyncBinding(source)).resolves.toMatchObject({
          namespace: '["https://node.test/idp","https://node.test/storage","app","user"]',
          id: resource.id,
        });
        await local.executeRaw("INSERT INTO items (value) VALUES ('still detached')");
        expect(attempts).toBe(1);
        await local.executeRaw("DELETE FROM items WHERE value = 'still detached'");
        if (result === "published") {
          const binding = await readSqlSyncBinding(source);
          await source.replaceInitialRestoreTag(
            binding?.tag,
            new TextEncoder().encode('["old-format","id"]')
          );
          await expect(upload.approve(source)).rejects.toThrow("Invalid local Storage binding");
          expect(catalog.findSqlDatabaseByCreationKey).toHaveBeenCalledTimes(1);
        }
      } else await expect(readSqlSyncBinding(source)).resolves.toBeUndefined();
    } finally {
      uuid.mockRestore();
      await sync?.close();
    }
    await expect(local.executeRaw("SELECT value FROM items")).resolves.toMatchObject([
      { rows: [[{ type: "text", value: "local data" }]] },
    ]);
    expect(open).not.toHaveBeenCalled();
  } finally {
    bindingWrite.mockRestore();
    open.mockRestore();
    local.close();
    staged.close();
    source.close();
    stage.close();
    vi.unstubAllGlobals();
  }
});
