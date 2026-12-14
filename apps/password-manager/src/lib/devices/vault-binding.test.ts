// @vitest-environment playwright

import { getBrowserPeerStore, type PeerStoreSettings } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  claimVaultSyncMode,
  readVaultSyncMode,
  recordPristineVault,
  saveDeviceSettings,
} from "./vault-binding";

const deviceStore = "password-manager-devices";
const roomA = "a".repeat(64);
const roomB = "b".repeat(64);
const signaling = "wss://signaling.test/v1/ws";
const otherSignaling = "wss://signaling.test/other/v1/ws";

async function openBindingStore(): Promise<IDBDatabase> {
  return new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open(deviceStore, 1);
    request.onupgradeneeded = () => request.result.createObjectStore("local");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function withBindingStore(write: (store: IDBObjectStore) => void): Promise<void> {
  const db = await openBindingStore();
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
  await withBindingStore((store) => store.put(value, "vaultSyncMode"));
}

async function clearRecords(): Promise<void> {
  await withBindingStore((store) => store.clear());
}

async function claim(roomId: string) {
  const store = await getBrowserPeerStore();
  await recordPristineVault();
  await saveDeviceSettings({ ...store.settings, roomId, signalingUrl: signaling });
  return claimVaultSyncMode({ kind: "direct", roomId });
}

beforeEach(async () => {
  await clearRecords();
});

afterEach(async () => {
  await clearRecords();
});

it("binds a vault database that already used server sync to a Room", async () => {
  await writeRecord({ kind: "storage" });
  await expect(readVaultSyncMode()).resolves.toBeUndefined();

  const claimed = await claim(roomA);
  expect(claimed).toEqual({ kind: "direct", roomId: roomA });
  await expect(readVaultSyncMode()).resolves.toEqual({ kind: "direct", roomId: roomA });
});

it("keeps the first Room and refuses every rebinding", async () => {
  await claim(roomA);
  await expect(claim(roomB)).rejects.toThrow(/already bound to another Room/);
  await expect(readVaultSyncMode()).resolves.toEqual({ kind: "direct", roomId: roomA });

  const store = await getBrowserPeerStore();
  const otherRoom: PeerStoreSettings = { ...store.settings, roomId: roomB };
  await expect(saveDeviceSettings(otherRoom)).rejects.toThrow(/already bound to another Room/);
  const sameRoom: PeerStoreSettings = { ...store.settings, signalingUrl: otherSignaling };
  await saveDeviceSettings(sameRoom);
  expect((await getBrowserPeerStore()).settings.signalingUrl).toBe(otherSignaling);
});

it("refuses a Room for a retained database without local provenance", async () => {
  const store = await getBrowserPeerStore();
  await saveDeviceSettings({ ...store.settings, roomId: roomA, signalingUrl: signaling });
  await expect(claimVaultSyncMode({ kind: "direct", roomId: roomA })).rejects.toThrow(
    /unknown sync history/
  );
  await expect(readVaultSyncMode()).resolves.toBeUndefined();
});
