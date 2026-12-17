// @vitest-environment playwright

import { deriveRoomId, getBrowserPeerStore, type PeerStoreSettings } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  claimLoggerSyncMode,
  clearLoggerSyncMode,
  readLoggerSyncMode,
  restartLoggerSyncMode,
  saveDeviceSettings,
} from "./sync-binding";

const deviceStore = "logger-devices";
const roomA = "a".repeat(64);
const roomB = "b".repeat(64);
const signaling = "wss://signaling.test/v1/ws";
const otherSignaling = "wss://signaling.test/other/v1/ws";
const phrase = "legal winner thank year wave sausage worth useful legal winner thank yellow";
const phraseRoom = "4bf0569dd7a2c8764df73525224b5f319e1845af7d0ffe8dfee5ff91213d3c0c";

async function withBindingStore(write: (store: IDBObjectStore) => void): Promise<void> {
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(deviceStore, 1);
    request.onupgradeneeded = () => request.result.createObjectStore("local");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try {
    const tx = db.transaction("local", "readwrite");
    const done = new Promise<void>((resolve, reject) => {
      tx.oncomplete = () => resolve();
      tx.onabort = () => reject(tx.error);
    });
    write(tx.objectStore("local"));
    await done;
  } finally {
    db.close();
  }
}

async function writeRecord(value: unknown): Promise<void> {
  await withBindingStore((store) => store.put(value, "loggerSyncMode"));
}

async function seedOldClaim() {
  const roomId = roomA;
  const store = await getBrowserPeerStore();
  await saveDeviceSettings({ ...store.settings, roomId, signalingUrl: signaling });
  const previous = { kind: "direct", roomId } as const;
  await writeRecord(previous);
  return previous;
}

beforeEach(async () => {
  await withBindingStore((store) => store.clear());
});

afterEach(async () => {
  await withBindingStore((store) => store.clear());
});

it("binds a Logger installation that already used server sync to a Room", async () => {
  await writeRecord({ kind: "storage" });
  await expect(readLoggerSyncMode()).resolves.toBeUndefined();

  const store = await getBrowserPeerStore();
  await store.saveSettings({ roomId: phraseRoom, signalingUrl: signaling });
  const claimed = await claimLoggerSyncMode(phraseRoom, phrase.toUpperCase());
  expect(claimed).toEqual({
    kind: "direct",
    roomId: phraseRoom,
    phrase,
    revision: expect.any(String),
  });
  await expect(readLoggerSyncMode()).resolves.toEqual(claimed);
});

it("does not claim a Room with a code for another Room", async () => {
  const store = await getBrowserPeerStore();
  await store.saveSettings({ roomId: roomA, signalingUrl: signaling });
  await expect(claimLoggerSyncMode(roomA, phrase)).rejects.toThrow(/does not match/);
  await expect(readLoggerSyncMode()).resolves.toBeUndefined();
});

it("atomically replaces the expected binding with the new Room and code", async () => {
  const previous = await seedOldClaim();
  const next = await restartLoggerSyncMode(previous, phrase);
  expect(next).toEqual({
    kind: "direct",
    roomId: phraseRoom,
    phrase,
    revision: expect.any(String),
  });
  await expect(readLoggerSyncMode()).resolves.toEqual(next);
});

it("allows only one concurrent restart from the same binding", async () => {
  const previous = await seedOldClaim();
  const attempts = await Promise.allSettled([
    restartLoggerSyncMode(previous, phrase),
    restartLoggerSyncMode(previous, phrase),
  ]);
  const successes = attempts.filter((attempt) => attempt.status === "fulfilled");
  const failures = attempts.filter((attempt) => attempt.status === "rejected");
  expect(successes).toHaveLength(1);
  expect(failures).toHaveLength(1);
  expect(failures[0]).toMatchObject({
    reason: expect.objectContaining({ message: expect.stringMatching(/binding changed/) }),
  });
  if (successes[0]?.status !== "fulfilled") throw new Error("Expected a successful restart");
  await expect(readLoggerSyncMode()).resolves.toEqual(successes[0].value);
  await expect(restartLoggerSyncMode(previous, phrase)).rejects.toThrow(/binding changed/);
  const first = successes[0].value;
  const second = await restartLoggerSyncMode(first, phrase);
  expect(second.revision).not.toBe(first.revision);
  await expect(restartLoggerSyncMode(first, phrase)).rejects.toThrow(/binding changed/);
  await expect(readLoggerSyncMode()).resolves.toEqual(second);
});

it("keeps the old binding if the replacement transaction aborts", async () => {
  const previous = await seedOldClaim();
  const originalPut = IDBObjectStore.prototype.put;
  const put = vi.spyOn(IDBObjectStore.prototype, "put").mockImplementation(function (
    this: IDBObjectStore,
    value,
    key
  ) {
    const request = originalPut.call(this, value, key);
    this.transaction.abort();
    return request;
  });
  try {
    await expect(restartLoggerSyncMode(previous, phrase)).rejects.toThrow(/transaction aborted/);
  } finally {
    put.mockRestore();
  }
  await expect(readLoggerSyncMode()).resolves.toEqual(previous);
});

it("keeps the old binding when the new code is invalid", async () => {
  const previous = await seedOldClaim();
  await expect(restartLoggerSyncMode(previous, "invalid code")).rejects.toThrow(
    /Invalid Room phrase/
  );
  await expect(readLoggerSyncMode()).resolves.toEqual(previous);
});

it("clears the Room binding so a claim can select a Room again", async () => {
  const previous = await seedOldClaim();
  await clearLoggerSyncMode();
  await expect(readLoggerSyncMode()).resolves.toBeUndefined();
  await expect(restartLoggerSyncMode(previous, phrase)).rejects.toThrow(/binding changed/);

  const store = await getBrowserPeerStore();
  await store.saveSettings({ roomId: phraseRoom, signalingUrl: signaling });
  await expect(claimLoggerSyncMode(phraseRoom, phrase)).resolves.toMatchObject({
    roomId: phraseRoom,
  });
});

it("keeps the first Room and refuses every rebinding", async () => {
  await seedOldClaim();
  const otherCode =
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
  await expect(claimLoggerSyncMode(await deriveRoomId(otherCode), otherCode)).rejects.toThrow(
    /already bound to another Room/
  );
  await expect(readLoggerSyncMode()).resolves.toEqual({ kind: "direct", roomId: roomA });

  const store = await getBrowserPeerStore();
  const otherRoom: PeerStoreSettings = { ...store.settings, roomId: roomB };
  await expect(saveDeviceSettings(otherRoom)).rejects.toThrow(/already bound to another Room/);
  const sameRoom: PeerStoreSettings = { ...store.settings, signalingUrl: otherSignaling };
  await saveDeviceSettings(sameRoom);
  expect((await getBrowserPeerStore()).settings.signalingUrl).toBe(otherSignaling);
});
