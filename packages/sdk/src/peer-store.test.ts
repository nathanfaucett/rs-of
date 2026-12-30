import { IDBDatabase, IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { hex, isPeerKey, verifyPeerSignature } from "./peer-identity.js";
import { BrowserPeerStore, getBrowserPeerStore } from "./peer-store.js";

const app = "demo";
const databaseName = "demo.peer";
const remote = "c2".repeat(32);
const other = "5a".repeat(32);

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
  expect(shared.approvals.list()).toEqual([]);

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

it("keeps duplicate-safe approvals across reopen and emits watch initial state plus updates", async () => {
  const store = await BrowserPeerStore.open(app);
  const seen: (readonly string[])[] = [];
  const unwatch = store.approvals.watch((keys) => seen.push(keys));
  await expect(store.approvals.add("invalid")).rejects.toThrow("Invalid Peer key");
  await expect(store.approvals.add(store.identity.publicKey)).rejects.toThrow("Invalid Peer key");
  await expect(store.removeApproval("invalid")).rejects.toThrow("Invalid Peer key");
  await expect(store.removeApproval(store.identity.publicKey)).rejects.toThrow("Invalid Peer key");
  await store.approvals.add(remote);
  await store.approvals.add(remote);
  await store.approvals.add(other);
  expect(store.approvals.list()).toEqual([remote, other]);

  const reopened = await BrowserPeerStore.open(app);
  expect(reopened.approvals.list()).toEqual([remote, other]);
  reopened.close();

  await store.removeApproval(remote);
  await store.removeApproval(remote);
  expect(store.approvals.list()).toEqual([other]);
  expect(seen).toEqual([[], [remote], [remote, other], [other]]);
  unwatch();
  await store.removeApproval(other);
  expect(seen).toEqual([[], [remote], [remote, other], [other]]);
  store.close();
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

it("keeps the identity, approvals, and Room of each app apart", async () => {
  const [first, second] = await Promise.all(["one", "two"].map((id) => BrowserPeerStore.open(id)));
  if (!first || !second) throw new Error("Missing store");
  expect(first.identity.publicKey).not.toBe(second.identity.publicKey);
  await first.approvals.add(remote);
  await second.approvals.add(remote);
  await first.updateSettings(() => ({ signalingUrl: "", room }));
  await first.removeApproval(remote);
  await new Promise((done) => setTimeout(done, 20));
  expect(second.approvals.list()).toEqual([remote]);
  expect(await second.reloadSettings()).toEqual({ signalingUrl: "" });
  first.close();
  second.close();
  await expect(BrowserPeerStore.open("a.b")).rejects.toThrow("app ID");
});

it("fails closed for a removed key in the current runtime when the write fails and reports a retry", async () => {
  const store = await BrowserPeerStore.open(app);
  await store.approvals.add(remote);
  const active = store.approvals.signal(remote);
  expect(active.aborted).toBe(false);

  vi.spyOn(IDBDatabase.prototype, "transaction").mockImplementationOnce(() => {
    throw new Error("storage unavailable");
  });
  const removal = store.removeApproval(remote);
  expect(store.approvals.list()).toEqual([]);
  expect(active.aborted).toBe(true);
  expect(store.approvals.signal(remote).aborted).toBe(true);
  await expect(removal).rejects.toThrow("retry removal");

  await store.removeApproval(remote);
  const reopened = await BrowserPeerStore.open(app);
  expect(reopened.approvals.list()).toEqual([]);
  reopened.close();
  store.close();
});

it("stops use of a removed key in other live tabs immediately, even when the write fails", async () => {
  const tabA = await BrowserPeerStore.open(app);
  await tabA.approvals.add(remote);
  const tabB = await BrowserPeerStore.open(app);
  expect(tabB.approvals.list()).toEqual([remote]);
  const signalB = tabB.approvals.signal(remote);

  await tabA.removeApproval(remote);
  await vi.waitFor(() => expect(tabB.approvals.list()).toEqual([]));
  expect(signalB.aborted).toBe(true);
  tabA.close();
  tabB.close();

  const failingA = await BrowserPeerStore.open(app);
  await failingA.approvals.add(other);
  const failingB = await BrowserPeerStore.open(app);
  expect(failingB.approvals.list()).toEqual([other]);
  const failingSignal = failingB.approvals.signal(other);
  vi.spyOn(IDBDatabase.prototype, "transaction").mockImplementationOnce(() => {
    throw new Error("storage unavailable");
  });
  await expect(failingA.removeApproval(other)).rejects.toThrow("retry removal");
  await vi.waitFor(() => expect(failingB.approvals.list()).toEqual([]));
  expect(failingSignal.aborted).toBe(true);
  failingA.close();
  failingB.close();
});
