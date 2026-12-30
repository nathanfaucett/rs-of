// @vitest-environment playwright

import { getBrowserPeerStore, type PeerStoreSettings } from "@ofsdk/sdk";
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  claimVaultSyncMode,
  readVaultSyncMode,
  recordPristineVault,
  roomDatabase,
  saveDeviceSettings,
} from "./vault-binding";

const deviceStore = "password-manager-devices";
const databaseName = "password-manager";
const roomA = "a".repeat(64);
const roomB = "b".repeat(64);
const signaling = "wss://signaling.test";
const otherSignaling = "wss://other-signaling.test";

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

async function clearRecords(): Promise<void> {
  await withBindingStore((store) => store.clear());
}

async function claim(roomId: string) {
  const store = await getBrowserPeerStore();
  await recordPristineVault(databaseName);
  await saveDeviceSettings({ ...store.settings, roomId, signalingUrl: signaling });
  return claimVaultSyncMode({ kind: "direct", roomId, databaseName });
}

beforeEach(async () => {
  await clearRecords();
});

afterEach(async () => {
  await clearRecords();
});

it.each([null, { kind: "storage" }])("does not treat a saved %j as unbound", async (record) => {
  await withBindingStore((store) => store.put(record, "vaultSyncMode"));
  await expect(readVaultSyncMode()).rejects.toThrow(/Could not read vault sync mode/);
  await expect(claim(roomA)).rejects.toThrow(/Could not read vault sync mode/);
});

it("binds an unbound vault with known local provenance to a Room", async () => {
  await expect(readVaultSyncMode()).resolves.toBeUndefined();

  const claimed = await claim(roomA);
  expect(claimed).toEqual({ kind: "direct", roomId: roomA, databaseName });
  await expect(readVaultSyncMode()).resolves.toEqual({
    kind: "direct",
    roomId: roomA,
    databaseName,
  });
});

it("keeps the first Room and refuses every rebinding", async () => {
  await claim(roomA);
  await expect(claim(roomB)).rejects.toThrow(/already bound to another Room/);
  await expect(readVaultSyncMode()).resolves.toEqual({
    kind: "direct",
    roomId: roomA,
    databaseName,
  });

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
  await expect(claimVaultSyncMode({ kind: "direct", roomId: roomA, databaseName })).rejects.toThrow(
    /unknown sync history/
  );
  await expect(readVaultSyncMode()).resolves.toBeUndefined();
});

it("keeps the bound vault ahead of the open vault and distinguishes an empty profile from an ambiguous one", () => {
  const vaults = [{ databaseName: "work" }, { databaseName: "home" }];
  expect(roomDatabase("work", "home", vaults, false)).toBe("work");
  expect(roomDatabase(undefined, "home", vaults, false)).toBe("home");
  expect(roomDatabase(undefined, undefined, vaults, false)).toBeUndefined();
  expect(roomDatabase(undefined, undefined, vaults.slice(1), false)).toBe("home");
  expect(roomDatabase(undefined, undefined, vaults.slice(1), true)).toBe(databaseName);
  expect(roomDatabase(undefined, undefined, [], false)).toBe(databaseName);
});
