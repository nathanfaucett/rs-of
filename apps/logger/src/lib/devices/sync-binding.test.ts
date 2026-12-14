// @vitest-environment playwright

import { getBrowserPeerStore, type PeerStoreSettings } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it } from "vitest";
import { claimLoggerSyncMode, readLoggerSyncMode, saveDeviceSettings } from "./sync-binding";

const deviceStore = "logger-devices";
const roomA = "a".repeat(64);
const roomB = "b".repeat(64);
const signaling = "wss://signaling.test/v1/ws";
const otherSignaling = "wss://signaling.test/other/v1/ws";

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

async function claim(roomId: string) {
  const store = await getBrowserPeerStore();
  await saveDeviceSettings({ ...store.settings, roomId, signalingUrl: signaling });
  return claimLoggerSyncMode({ kind: "direct", roomId });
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

  const claimed = await claim(roomA);
  expect(claimed).toEqual({ kind: "direct", roomId: roomA });
  await expect(readLoggerSyncMode()).resolves.toEqual({ kind: "direct", roomId: roomA });
});

it("keeps the first Room and refuses every rebinding", async () => {
  await claim(roomA);
  await expect(claim(roomB)).rejects.toThrow(/already bound to another Room/);
  await expect(readLoggerSyncMode()).resolves.toEqual({ kind: "direct", roomId: roomA });

  const store = await getBrowserPeerStore();
  const otherRoom: PeerStoreSettings = { ...store.settings, roomId: roomB };
  await expect(saveDeviceSettings(otherRoom)).rejects.toThrow(/already bound to another Room/);
  const sameRoom: PeerStoreSettings = { ...store.settings, signalingUrl: otherSignaling };
  await saveDeviceSettings(sameRoom);
  expect((await getBrowserPeerStore()).settings.signalingUrl).toBe(otherSignaling);
});
