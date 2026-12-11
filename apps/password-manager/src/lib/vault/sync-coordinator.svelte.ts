import type { ApplicationSdk, ApplicationSyncStatus } from "@ofsdk/sdk";
import type { DirectStatus, Invitation, Pairing } from "./direct-sync";
import { openSharedDatabase } from "./storage/shared-database";
import { validateVaultDatabase, vaultHistoryRecords } from "./storage/vault-format";

type Database = Awaited<ReturnType<typeof openSharedDatabase>>;
type Attach = (options: Parameters<Pairing["attach"]>[1]) => {
  detach(revoke?: boolean): Promise<void>;
};
type Active = { attach: Attach; database: Database; attachment: ReturnType<Attach> };
type Status = "idle" | ApplicationSyncStatus["status"];

let storageGeneration: number | undefined;
let requested: Attach | undefined;
let active: Active | undefined;
let transition = Promise.resolve();
let status = $state<Status>("idle");
let directStatus = $state<DirectStatus | "local">("local");
let directPeer = $state<Invitation>();

/** Compose an explicit sync choice here. All choices share one database policy and worker slot. */
function switchTo(attach?: Attach, retireVault?: () => Promise<void>, revoke = false) {
  requested = attach;
  status = attach ? "connecting" : "idle";
  transition = transition
    .catch(() => {})
    .then(async () => {
      try {
        if (active) {
          await active.attachment.detach(revoke);
          active.database.close();
          active = undefined;
        }
      } finally {
        await retireVault?.();
      }
      if (attach && requested === attach) await start(attach);
    })
    .catch((cause: unknown) => {
      if (attach && requested === attach) status = "error";
      throw cause;
    });
  return transition;
}

async function start(attach: Attach) {
  let database: Database | undefined;
  try {
    database = await openSharedDatabase();
    if (requested !== attach) return;
    const attachment = attach({
      database,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
    });
    active = { attach, database, attachment };
    database = undefined;
  } catch {
    if (requested === attach) status = "error";
  } finally {
    database?.close();
  }
}

export const syncCoordinator = {
  get status() {
    return status;
  },
  get directStatus() {
    return directStatus;
  },
  get directPeer() {
    return directPeer;
  },
  async startDirect(pairing: Pairing, remote: Invitation) {
    let installed = false;
    try {
      if (storageGeneration !== undefined || directPeer)
        throw new Error("Stop the current sync mode first.");
      const attach: Attach = (options) => {
        const attachment = pairing.attach(remote, options, (next) => {
          if (requested !== attach) return;
          directStatus = next;
          status = next === "waiting" ? "connecting" : next === "stopped" ? "error" : next;
        });
        installed = true;
        return attachment;
      };
      directPeer = remote;
      directStatus = "connecting";
      await switchTo(attach);
      if (!installed) throw new Error("Direct sync could not start.");
    } finally {
      if (!installed) {
        pairing.close();
        if (directPeer === remote) {
          directPeer = undefined;
          directStatus = "stopped";
        }
      }
    }
  },
  async revokeDirect() {
    if (!directPeer || storageGeneration !== undefined) return;
    directStatus = "stopped";
    await switchTo(undefined, undefined, true);
    directPeer = undefined;
  },
  updateStorageSession(
    sdk: ApplicationSdk,
    generation: number | undefined,
    retireVault: () => Promise<void>
  ) {
    if (storageGeneration === generation) return transition;
    const retiring = storageGeneration !== undefined;
    storageGeneration = generation;
    directPeer = undefined;
    directStatus = "local";
    return switchTo(
      generation === undefined ? undefined : (options) => sdk.attachSqlDatabase(options),
      retiring ? retireVault : undefined
    );
  },
  reportStorageStatus(next: ApplicationSyncStatus) {
    if (
      storageGeneration !== undefined &&
      active &&
      active.attach === requested &&
      active.database.storageName === next.databaseName
    )
      status = next.status;
  },
  stop() {
    storageGeneration = undefined;
    directPeer = undefined;
    directStatus = "local";
    return switchTo();
  },
};
