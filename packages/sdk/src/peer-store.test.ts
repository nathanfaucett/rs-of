import { IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { hex, isPeerKey, verifyPeerSignature } from "./peer-identity.js";
import { BrowserPeerStore, getBrowserPeerStore } from "./peer-store.js";

const app = "demo";
const databaseName = "demo.peer";

beforeEach(() => {
  vi.stubGlobal("indexedDB", new IDBFactory());
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function readRecord<T>(key: string): Promise<T | undefined> {
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(databaseName);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try {
    return await new Promise<T | undefined>((resolve, reject) => {
      const request = db.transaction("local").objectStore("local").get(key);
      request.onsuccess = () => resolve(request.result as T | undefined);
      request.onerror = () => reject(request.error);
    });
  } finally {
    db.close();
  }
}

it("shares one instance with a nonextractable identity that survives reopen", async () => {
  const shared = await getBrowserPeerStore(app);
  expect(await getBrowserPeerStore(app)).toBe(shared);
  expect(isPeerKey(shared.identity.publicKey)).toBe(true);
  const message = new TextEncoder().encode("device identity");
  const signature = await shared.identity.sign(message);
  expect(await verifyPeerSignature(shared.identity.publicKey, message, hex(signature))).toBe(true);
  const pair = await readRecord<CryptoKeyPair>("identity");
  expect(pair?.privateKey.extractable).toBe(false);
  expect(pair?.privateKey.algorithm).toMatchObject({ name: "Ed25519" });
  expect(shared.settings).toEqual({ signalingUrl: "" });
  expect(await readRecord("approvals")).toBeUndefined();

  const reopened = await BrowserPeerStore.open(app);
  expect(reopened.identity.publicKey).toBe(shared.identity.publicKey);
  reopened.close();
});

it("converges concurrent first launches on one key", async () => {
  const [first, second] = await Promise.all([
    BrowserPeerStore.open(app),
    BrowserPeerStore.open(app),
  ]);
  expect(first.identity.publicKey).toBe(second.identity.publicKey);
  expect(isPeerKey(first.identity.publicKey)).toBe(true);
  const reopened = await BrowserPeerStore.open(app);
  expect(reopened.identity.publicKey).toBe(first.identity.publicKey);
  first.close();
  second.close();
  reopened.close();
});

const room = {
  id: "b0".repeat(32),
  phrase: "one two",
  signalingUrl: "wss://signaling.example",
  revision: "1",
  details: { databaseName: "demo.records" },
};

it("replaces settings atomically and keeps the saved ones after an error", async () => {
  const store = await BrowserPeerStore.open(app);
  for (const invalid of [
    { signalingUrl: "not a url" },
    { signalingUrl: "https://signaling.example" },
    { signalingUrl: "", room: { ...room, id: "not-a-room-id" } },
    { signalingUrl: "", room: { ...room, signalingUrl: "" } },
  ]) {
    await expect(store.updateSettings(() => invalid)).rejects.toThrow(
      "Could not read device settings"
    );
  }
  expect(store.settings).toEqual({ signalingUrl: "" });

  const next = { signalingUrl: "wss://owner:secret@signaling.example", room };
  await store.updateSettings(() => next);
  await expect(
    store.updateSettings((saved) => {
      expect(saved).toEqual(next);
      throw new Error("refused");
    })
  ).rejects.toThrow("refused");
  expect(store.settings).toEqual(next);
  const reopened = await BrowserPeerStore.open(app);
  expect(reopened.settings).toEqual(next);
  reopened.close();
  store.close();
});

it("keeps the identity and Room of each app apart", async () => {
  const [first, second] = await Promise.all(["one", "two"].map((id) => BrowserPeerStore.open(id)));
  if (!first || !second) throw new Error("Missing store");
  expect(first.identity.publicKey).not.toBe(second.identity.publicKey);
  await first.updateSettings(() => ({ signalingUrl: "", room }));
  expect(await second.reloadSettings()).toEqual({ signalingUrl: "" });
  first.close();
  second.close();
  await expect(BrowserPeerStore.open("a.b")).rejects.toThrow("app ID");
});
