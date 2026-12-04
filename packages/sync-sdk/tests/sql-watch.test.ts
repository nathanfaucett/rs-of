import { readFile } from "node:fs/promises";
import { Database } from "@ofsdk/sql";
import { indexedDB } from "fake-indexeddb";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { initSync } from "../../sql/pkg/ofdb_wasm.js";
import { watchSqlNamedSync } from "../src/browser";

initSync({
  module: await readFile(new URL("../../sql/pkg/ofdb_wasm_bg.wasm", import.meta.url)),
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

const browser = new EventTarget();
beforeEach(() => {
  vi.stubGlobal("indexedDB", indexedDB);
  vi.stubGlobal("localStorage", { getItem: () => null });
  vi.stubGlobal("navigator", {});
  vi.stubGlobal("addEventListener", browser.addEventListener.bind(browser));
  vi.stubGlobal("removeEventListener", browser.removeEventListener.bind(browser));
});
afterEach(() => vi.unstubAllGlobals());

function holdLookup() {
  let release!: () => void;
  const promise = new Promise<undefined>((resolve) => {
    release = () => resolve(undefined);
  });
  return { promise, release };
}

async function open(databaseName: string) {
  const database = await Database.open(databaseName);
  return {
    database,
    storage: {
      findSqlDatabaseByCreationKey: vi.fn<
        (_key: string, signal?: AbortSignal) => Promise<undefined>
      >(async () => undefined),
      ensureDatabase: vi.fn(async () => {
        throw new Error("Storage unavailable");
      }),
      getStorageToken: vi.fn(),
    },
    options: {
      databaseName,
      creationKey: databaseName,
      name: "Local database",
      records: [],
      validate: async () => {},
      onStatus: vi.fn(),
      onLocalChange: vi.fn(),
    },
  };
}

it("wakes for a first commit during lookup without overlapping the lookup", async () => {
  const { database, storage, options } = await open("watch-during-lookup");
  const lookup = holdLookup();
  storage.findSqlDatabaseByCreationKey.mockReturnValueOnce(lookup.promise);
  const watch = watchSqlNamedSync(database, context, storage, options);
  const client = database.client();
  try {
    await vi.waitFor(() => expect(storage.findSqlDatabaseByCreationKey).toHaveBeenCalledOnce());
    await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY)");
    await vi.waitFor(() => expect(options.onLocalChange).toHaveBeenCalled());
    expect(storage.findSqlDatabaseByCreationKey).toHaveBeenCalledOnce();
    expect(storage.ensureDatabase).not.toHaveBeenCalled();

    lookup.release();
    await vi.waitFor(() => expect(storage.ensureDatabase).toHaveBeenCalledOnce());
  } finally {
    lookup.release();
    await watch.close();
    client.close();
    database.close();
  }
});

it("waits when empty and retries on online events after a failure", async () => {
  const { database, storage, options } = await open("watch-empty");
  const watch = watchSqlNamedSync(database, context, storage, options);
  const client = database.client();
  try {
    await vi.waitFor(() => expect(options.onStatus).toHaveBeenLastCalledWith({ status: "idle" }));
    expect(storage.ensureDatabase).not.toHaveBeenCalled();
    await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY)");
    await vi.waitFor(() =>
      expect(options.onStatus).toHaveBeenLastCalledWith({
        status: "error",
        error: new Error("Storage unavailable"),
      })
    );
    expect(storage.ensureDatabase).toHaveBeenCalledOnce();
    browser.dispatchEvent(new Event("online"));
    await vi.waitFor(() => expect(storage.ensureDatabase).toHaveBeenCalledTimes(2));
  } finally {
    await watch.close();
    client.close();
    database.close();
  }
});

it("starts with existing local history and leaves the database open on abort", async () => {
  const { database, storage, options } = await open("watch-abort");
  const client = database.client();
  await client.executeRaw("CREATE TABLE items (id UUID PRIMARY KEY)");
  const lookup = holdLookup();
  storage.findSqlDatabaseByCreationKey.mockReturnValueOnce(lookup.promise);
  const controller = new AbortController();
  const watch = watchSqlNamedSync(database, context, storage, {
    ...options,
    signal: controller.signal,
  });
  try {
    await vi.waitFor(() => expect(storage.findSqlDatabaseByCreationKey).toHaveBeenCalledOnce());
    const [, attemptSignal] = storage.findSqlDatabaseByCreationKey.mock.calls[0] ?? [];
    expect(attemptSignal?.aborted).toBe(false);
    controller.abort();
    expect(attemptSignal?.aborted).toBe(true);
    lookup.release();
    await watch.close();
    expect(storage.ensureDatabase).not.toHaveBeenCalled();
    options.onLocalChange.mockClear();
    browser.dispatchEvent(new Event("online"));
    await client.executeRaw("INSERT INTO items DEFAULT VALUES");
    expect(options.onLocalChange).not.toHaveBeenCalled();
    expect(options.onStatus.mock.calls).toEqual([[{ status: "connecting" }]]);
    expect(storage.findSqlDatabaseByCreationKey).toHaveBeenCalledOnce();
  } finally {
    lookup.release();
    await watch.close();
    client.close();
    database.close();
  }
});

it("wakes on foreground events only while attached", async () => {
  const document = Object.assign(new EventTarget(), { visibilityState: "hidden" });
  vi.stubGlobal("document", document);
  const removeWindowListener = vi.spyOn(browser, "removeEventListener");
  vi.stubGlobal("removeEventListener", removeWindowListener.bind(browser));
  const removeDocumentListener = vi.spyOn(document, "removeEventListener");
  const { database, storage, options } = await open("watch-foreground");
  const controller = new AbortController();
  const watch = watchSqlNamedSync(database, context, storage, {
    ...options,
    signal: controller.signal,
  });
  const idle = (count: number) =>
    vi.waitFor(() =>
      expect(options.onStatus.mock.calls.filter(([state]) => state.status === "idle")).toHaveLength(
        count
      )
    );
  try {
    await idle(1);
    document.dispatchEvent(new Event("visibilitychange"));
    await Promise.resolve();
    expect(options.onStatus).toHaveBeenCalledTimes(2);
    browser.dispatchEvent(new Event("focus"));
    await idle(2);
    browser.dispatchEvent(new Event("pageshow"));
    await idle(3);
    document.visibilityState = "visible";
    document.dispatchEvent(new Event("visibilitychange"));
    await idle(4);
    expect(storage.findSqlDatabaseByCreationKey).toHaveBeenCalledTimes(4);
    controller.abort();
    await watch.close();
    for (const event of ["online", "focus", "pageshow"])
      expect(removeWindowListener).toHaveBeenCalledWith(event, expect.any(Function));
    expect(removeDocumentListener).toHaveBeenCalledWith("visibilitychange", expect.any(Function));
  } finally {
    await watch.close();
    database.close();
    removeWindowListener.mockRestore();
    removeDocumentListener.mockRestore();
  }
});

it.each([new Error("Catalog unavailable"), { reason: "Catalog unavailable" }])(
  "reports the original startup failure: %s",
  async (cause) => {
    const { database, storage, options } = await open(`watch-cause-${crypto.randomUUID()}`);
    storage.findSqlDatabaseByCreationKey.mockRejectedValue(cause);
    const watch = watchSqlNamedSync(database, context, storage, options);
    try {
      await vi.waitFor(() => {
        const state = options.onStatus.mock.lastCall?.[0];
        expect(state?.status).toBe("error");
        expect(cause instanceof Error ? state.error : state.error.cause).toBe(cause);
      });
    } finally {
      await watch.close();
      database.close();
    }
  }
);
