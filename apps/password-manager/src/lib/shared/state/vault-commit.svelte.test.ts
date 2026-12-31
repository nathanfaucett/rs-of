// @vitest-environment playwright

import { Database } from "@ofsdk/sql";
import { afterEach, expect, it, vi } from "vitest";
import { goto } from "$app/navigation";
import { unlockEncryptedVault } from "$lib/vault/encrypted-vault";
import { createLocalSecretWorkflow } from "$lib/vault/secrets/workflow.svelte";
import { openVaultDatabase } from "$lib/vault/storage/shared-database";
import { VaultRegistry } from "$lib/vault/storage/VaultRegistry";
import { PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";
import type { ItemSnapshot, Secret } from "$lib/vault/types";
import { createVault, listVaults, localDatabase, type VaultIdentity } from "$lib/vault/vault";
import { clearStorage, secureNote, unlockVaultById } from "../../../test/utils";
import { vaultStateModule } from "./vault.svelte";

vi.mock("$app/navigation", () => ({ goto: vi.fn().mockResolvedValue(undefined) }));

const password = "synthetic-commit-password";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function transportPair() {
  interface Endpoint {
    queue: Uint8Array[];
    waiting: ((data: Uint8Array) => void) | undefined;
    cancel: (() => void) | undefined;
    closed: boolean;
    peer: Endpoint | undefined;
  }
  const endpoints: Endpoint[] = [0, 1].map(() => ({
    queue: [],
    waiting: undefined,
    cancel: undefined,
    closed: false,
    peer: undefined,
  }));
  const [first, second] = endpoints;
  if (!first || !second) throw new Error("Transport pair is required");
  first.peer = second;
  second.peer = first;
  return endpoints.map((endpoint) => ({
    canApply: () => !endpoint.closed,
    send(data: Uint8Array) {
      const peer = endpoint.peer;
      if (!peer) return Promise.reject(new Error("Transport peer is not connected"));
      const copy = new Uint8Array(data);
      if (peer.waiting) {
        peer.waiting(copy);
        peer.waiting = undefined;
      } else {
        peer.queue.push(copy);
      }
      return Promise.resolve();
    },
    receive() {
      if (endpoint.closed) return Promise.reject(new Error("Test transport is closed"));
      const data = endpoint.queue.shift();
      if (data) return Promise.resolve(data);
      return new Promise<Uint8Array>((resolve, reject) => {
        endpoint.waiting = resolve;
        endpoint.cancel = () => reject(new Error("Test transport is closed"));
      });
    },
    cancel() {
      endpoint.closed = true;
      endpoint.cancel?.();
    },
  }));
}

async function synchronizeHistory(left: Database, right: Database) {
  const [leftTransport, rightTransport] = transportPair();
  if (!leftTransport || !rightTransport) throw new Error("Transport pair is required");
  try {
    await Promise.all([
      left.synchronizeHistory(leftTransport, "initiator"),
      right.synchronizeHistory(rightTransport, "responder"),
    ]);
  } finally {
    leftTransport.cancel();
    rightTransport.cancel();
  }
}

afterEach(async () => {
  await vaultStateModule.lockVault();
  vaultStateModule.dispose();
  await clearStorage();
});

it("keeps the newest vault-list result when commit refreshes overlap", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Selector refresh race");
  const active = vaultStateModule.vaultData;
  if (!active) throw new Error("Expected the new vault to be unlocked");
  const label = active.vault.name;
  const id = active.vault.id;
  // Keep the selector visible while the vault is unlocked to test list updates.
  vaultStateModule.state = { status: "select-vault", vaults: [] };

  const older = deferred<VaultIdentity[]>();
  const newer = deferred<VaultIdentity[]>();
  const list = vi.spyOn(VaultRegistry.prototype, "listVaultIdentities");
  list.mockReturnValueOnce(older.promise).mockReturnValue(newer.promise);
  const stale = { id, label, status: "ready" as const, databaseName: "stale-database" };
  const latest = { id, label, status: "ready" as const, databaseName: "fresh-database" };

  try {
    // Every commit to the unlocked vault refreshes the selector list.
    await active.vault.createFolder("First commit");
    await vi.waitFor(() => expect(list).toHaveBeenCalledTimes(1));
    await active.vault.createFolder("Second commit");
    await vi.waitFor(() => expect(list.mock.calls.length).toBeGreaterThanOrEqual(2));

    older.resolve([stale]);
    newer.resolve([latest]);
    await expect
      .poll(() =>
        vaultStateModule.state.status === "select-vault" ? vaultStateModule.state.vaults : []
      )
      .toEqual([latest]);
  } finally {
    list.mockRestore();
  }
});

it("lists a vault created in the current runtime after locking it", async () => {
  await vaultStateModule.init();
  const label = "Incoming vault";
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault(label);
  const vault = vaultStateModule.vaultData;
  if (!vault) throw new Error("Expected the new vault to be unlocked");
  const identity = {
    id: vault.vault.id,
    label,
    status: "ready" as const,
    databaseName: PRIMARY_VAULT_DATABASE_NAME,
  };
  await vaultStateModule.lockVault();
  await vaultStateModule.unlockProfile(password);

  await expect
    .poll(() =>
      vaultStateModule.state.status === "select-vault" ? vaultStateModule.state.vaults : []
    )
    .toContainEqual(identity);
});

it("does not publish an in-flight refresh after the workflow is disposed", async () => {
  const vault = await createVault(password, "Retired view");
  const pending = deferred<ItemSnapshot>();
  const read = vi.spyOn(vault, "readItems").mockReturnValue(pending.promise);
  const workflow = createLocalSecretWorkflow({ vault });
  expect(read).toHaveBeenCalledOnce();
  workflow.dispose();

  pending.resolve({ items: [JSON.parse(secureNote("Retired plaintext")) as Secret], folders: [] });
  await pending.promise;
  await Promise.resolve();
  expect(workflow.records).toEqual([]);
  expect(workflow.detail).toBeNull();
  await vault.close();
});

it("does not publish an in-flight refresh after the vault locks", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Lock during refresh");
  const current = vaultStateModule.vaultData;
  if (!current) throw new Error("Expected the new vault to be unlocked");

  const workflow = createLocalSecretWorkflow({ vault: current.vault });
  await expect.poll(() => workflow.loading).toBe(false);
  const pending = deferred<ItemSnapshot>();
  const read = vi.spyOn(current.vault, "readItems").mockReturnValue(pending.promise);
  const refresh = workflow.refresh();
  expect(read).toHaveBeenCalledOnce();

  await vaultStateModule.lockVault();
  pending.resolve({ items: [JSON.parse(secureNote("Locked plaintext")) as Secret], folders: [] });
  await refresh;

  expect(workflow.records).toEqual([]);
  expect(workflow.detail).toBeNull();
  workflow.dispose();
});

it("discards rendered items and drafts and routes to the selector on lock", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Retire decrypted view");
  const current = vaultStateModule.vaultData;
  if (!current) throw new Error("Expected the new vault to be unlocked");

  const secret = JSON.parse(secureNote("Stored plaintext")) as Secret;
  await current.vault.encryptAndStore(JSON.stringify(secret));
  const workflow = createLocalSecretWorkflow({ vault: current.vault });
  try {
    await expect
      .poll(() => workflow.records)
      .toEqual([expect.objectContaining({ id: secret.id, notes: "Stored plaintext" })]);
    workflow.open(secret.id);
    workflow.edit(secret);
    const editor = workflow.editor;
    if (!editor) throw new Error("Expected the secret draft");
    editor.draft.notes = "Unsaved plaintext";
    expect(workflow.dirty).toBe(true);

    await vaultStateModule.lockVault();

    expect(workflow.records).toEqual([]);
    expect(workflow.trashRecords).toEqual([]);
    expect(workflow.editor).toBeNull();
    expect(workflow.detail).toBeNull();
    expect(workflow.canEdit).toBe(false);
    expect(vaultStateModule.vaultData).toBeNull();
    expect(vaultStateModule.state.status).toBe("locked");
    expect(goto).toHaveBeenLastCalledWith("/", { replaceState: true });
  } finally {
    workflow.dispose();
  }
});

it("refreshes the unlocked view after incoming history is applied in the current runtime", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Incoming history refresh");
  const dbName = (await listVaults())[0]?.databaseName;
  if (!dbName) throw new Error("Expected the vault database name");
  const current = vaultStateModule.vaultData;
  if (!current) throw new Error("Expected the new vault to be unlocked");

  const workflow = createLocalSecretWorkflow({ vault: current.vault });
  const localDb = await openVaultDatabase(dbName);
  const replicaDb = await Database.open(`incoming-history-${crypto.randomUUID()}`);
  let releaseReplicaClient: (() => void) | undefined;
  let closeReplicaVault: (() => Promise<void>) | undefined;
  try {
    await expect.poll(() => workflow.loading).toBe(false);
    await synchronizeHistory(localDb, replicaDb);
    const replicaClient = replicaDb.client();
    releaseReplicaClient = () => replicaClient.close();
    const replicaVault = await unlockEncryptedVault(
      localDatabase(replicaClient, true, replicaDb),
      password,
      current.vault.id
    );
    if (!replicaVault) throw new Error("Expected the replicated vault");
    closeReplicaVault = () => replicaVault.close();
    releaseReplicaClient = undefined;

    const incoming = await replicaVault.encryptAndStore(secureNote("Incoming history"));
    await synchronizeHistory(localDb, replicaDb);
    await expect
      .poll(() => workflow.records)
      .toEqual([expect.objectContaining({ id: incoming.id, name: "Incoming history" })]);
    workflow.open(incoming.id);
    await expect.poll(() => workflow.detail).toMatchObject({ name: "Incoming history" });
  } finally {
    workflow.dispose();
    if (closeReplicaVault) await closeReplicaVault();
    else {
      releaseReplicaClient?.();
      replicaDb.close();
    }
    localDb.close();
  }
});

it("refreshes the unlocked view after a local commit in the current runtime", async () => {
  await vaultStateModule.init();
  await vaultStateModule.setupMasterPassword(password);
  await vaultStateModule.createVault("Commit refresh");
  const current = vaultStateModule.vaultData;
  if (!current) throw new Error("Expected the new vault to be unlocked");

  const workflow = createLocalSecretWorkflow({ vault: current.vault });
  try {
    await expect.poll(() => workflow.loading).toBe(false);
    expect(workflow.records).toEqual([]);
    const writer = await unlockVaultById(password, current.vault.id);
    try {
      const incoming = await writer.encryptAndStore(secureNote("Incoming history"));
      await expect
        .poll(() => workflow.records)
        .toEqual([expect.objectContaining({ name: "Incoming history" })]);
      workflow.open(incoming.id);
      await expect.poll(() => workflow.detail).toMatchObject({ name: "Incoming history" });
    } finally {
      await writer.close();
    }
  } finally {
    workflow.dispose();
  }
});
