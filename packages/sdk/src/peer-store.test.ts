import { IDBDatabase, IDBFactory } from "fake-indexeddb";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { hex, isPeerKey, verifyPeerSignature } from "./peer-identity.js";
import { BrowserPeerStore, getBrowserPeerStore } from "./peer-store.js";

const databaseName = "ofsdk-peer-store";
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
  const shared = await getBrowserPeerStore();
  expect(await getBrowserPeerStore()).toBe(shared);
  expect(isPeerKey(shared.identity.publicKey)).toBe(true);
  const message = new TextEncoder().encode("device identity");
  const signature = await shared.identity.sign(message);
  expect(await verifyPeerSignature(shared.identity.publicKey, message, hex(signature))).toBe(true);
  const pair = await readRecord<CryptoKeyPair>("identity");
  expect(pair?.privateKey.extractable).toBe(false);
  expect(pair?.privateKey.algorithm).toMatchObject({ name: "Ed25519" });
  expect(shared.settings).toEqual({ roomId: "", signalingUrl: "" });
  expect(shared.approvals.list()).toEqual([]);

  const reopened = await BrowserPeerStore.open();
  expect(reopened.identity.publicKey).toBe(shared.identity.publicKey);
  reopened.close();
});

it("converges concurrent first launches on one key", async () => {
  const [first, second] = await Promise.all([BrowserPeerStore.open(), BrowserPeerStore.open()]);
  expect(first.identity.publicKey).toBe(second.identity.publicKey);
  expect(isPeerKey(first.identity.publicKey)).toBe(true);
  const reopened = await BrowserPeerStore.open();
  expect(reopened.identity.publicKey).toBe(first.identity.publicKey);
  first.close();
  second.close();
  reopened.close();
});

it("keeps duplicate-safe approvals across reopen and emits watch initial state plus updates", async () => {
  const store = await BrowserPeerStore.open();
  const seen: (readonly string[])[] = [];
  const unwatch = store.watchApprovals((keys) => seen.push(keys));
  await expect(store.addApproval("invalid")).rejects.toThrow("Invalid Peer key");
  await expect(store.addApproval(store.identity.publicKey)).rejects.toThrow("Invalid Peer key");
  await expect(store.removeApproval("invalid")).rejects.toThrow("Invalid Peer key");
  await expect(store.removeApproval(store.identity.publicKey)).rejects.toThrow("Invalid Peer key");
  await store.addApproval(remote);
  await store.addApproval(remote);
  await store.addApproval(other);
  expect(store.approvals.list()).toEqual([remote, other]);

  const reopened = await BrowserPeerStore.open();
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

it("persists valid settings and emits watch initial state plus updates", async () => {
  const store = await BrowserPeerStore.open();
  const seen: unknown[] = [];
  const unwatch = store.watchSettings((settings) => seen.push(settings));
  const roomId = "b0".repeat(32);
  await expect(store.saveSettings({ roomId: "not-a-room-id", signalingUrl: "" })).rejects.toThrow(
    "Invalid device settings"
  );
  await expect(
    store.saveSettings({
      roomId: "",
      signalingUrl: "https://user@host.example/ws",
    })
  ).rejects.toThrow("Invalid device settings");
  await expect(store.saveSettings({ roomId: "", signalingUrl: "not a url" })).rejects.toThrow(
    "Invalid device settings"
  );
  expect(store.settings).toEqual({ roomId: "", signalingUrl: "" });

  const next = { roomId, signalingUrl: "https://signaling.example/v1/ws" };
  await store.saveSettings(next);
  expect(store.settings).toEqual(next);
  const reopened = await BrowserPeerStore.open();
  expect(reopened.settings).toEqual(next);
  reopened.close();

  const protectedNext = {
    ...next,
    signalingUrl: "wss://owner:secret@signaling.example/v1/ws",
  };
  await store.saveSettings(protectedNext);
  expect(store.settings).toEqual(protectedNext);
  const protectedReopened = await BrowserPeerStore.open();
  expect(protectedReopened.settings).toEqual(protectedNext);
  protectedReopened.close();

  unwatch();
  await store.saveSettings({ roomId: "", signalingUrl: "" });
  expect(seen).toEqual([{ roomId: "", signalingUrl: "" }, next, protectedNext]);
  store.close();
});

it("fails closed for a removed key in the current runtime when the write fails and reports a retry", async () => {
  const store = await BrowserPeerStore.open();
  await store.addApproval(remote);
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
  const reopened = await BrowserPeerStore.open();
  expect(reopened.approvals.list()).toEqual([]);
  reopened.close();
  store.close();
});

it("stops use of a removed key in other live tabs immediately, even when the write fails", async () => {
  const tabA = await BrowserPeerStore.open();
  await tabA.addApproval(remote);
  const tabB = await BrowserPeerStore.open();
  expect(tabB.approvals.list()).toEqual([remote]);
  const signalB = tabB.approvals.signal(remote);

  await tabA.removeApproval(remote);
  await vi.waitFor(() => expect(tabB.approvals.list()).toEqual([]));
  expect(signalB.aborted).toBe(true);
  tabA.close();
  tabB.close();

  const failingA = await BrowserPeerStore.open();
  await failingA.addApproval(other);
  const failingB = await BrowserPeerStore.open();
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
