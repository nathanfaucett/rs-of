import type { ApplicationSdk, ApplicationSyncStatus } from "@ofsdk/sdk";
import {
  type DirectStatus,
  type Invitation,
  type Pairing,
  retryRevoke,
  vaultChainProtocol,
} from "./direct-sync";
import { openSharedDatabase } from "./storage/shared-database";
import { validateVaultDatabase, vaultHistoryRecords } from "./storage/vault-format";

type Database = Awaited<ReturnType<typeof openSharedDatabase>>;
type Attach = (options: Parameters<Pairing["attach"]>[1]) => {
  detach(revoke?: boolean): Promise<void>;
  request?(): void;
};
type Active = { attach: Attach; database: Database; attachment: ReturnType<Attach> };
type Status = "idle" | ApplicationSyncStatus["status"];

let storageGeneration: number | undefined;
let requested: Attach | undefined;
let active: Active | undefined;
let transition = Promise.resolve();
let status = $state<Status>("idle");
let directStatus = $state<DirectStatus | "local">("local");
let directPeer = $state.raw<Invitation>();
let localPeer: Invitation | undefined;
let pendingRevoke = $state.raw<{ local: Invitation; remote: Invitation }>();
let syncError = $state<string>();
const scopeError =
  "This vault database is already bound to a different sync scope or has no verified sync binding. Local vaults are still available.";

/** Compose an explicit sync choice here. All choices share one database policy and worker slot. */
function switchTo(
  attach?: Attach,
  scope?: string,
  retireVault?: () => Promise<void>,
  revoke = false
) {
  requested = attach;
  syncError = undefined;
  status = attach ? "connecting" : "idle";
  transition = transition
    .catch(() => {})
    .then(async () => {
      try {
        if (active) {
          const stopped = active;
          if (revoke) {
            active = undefined;
            try {
              await stopped.attachment.detach(true);
            } finally {
              stopped.database.close();
            }
          } else {
            await stopped.attachment.detach();
            active = undefined;
            stopped.database.close();
          }
        }
      } finally {
        await retireVault?.();
      }
      if (attach && scope && requested === attach) await start(attach, scope);
    })
    .catch((cause: unknown) => {
      if (attach && requested === attach) status = "error";
      throw cause;
    });
  return transition;
}

async function start(attach: Attach, scope: string) {
  let database: Database | undefined;
  try {
    database = await openSharedDatabase();
    if (requested !== attach) return;
    if (!(await database.bindSyncScope(scope))) throw new Error(scopeError);
    if (requested !== attach) return;
    const attachment = attach({
      database,
      records: vaultHistoryRecords,
      validate: validateVaultDatabase,
    });
    active = { attach, database, attachment };
    database = undefined;
  } catch (cause) {
    if (requested === attach) {
      status = "error";
      syncError = cause instanceof Error ? cause.message : "Could not start vault sync.";
    }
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
    return directPeer ?? pendingRevoke?.remote;
  },
  get revokePending() {
    return pendingRevoke !== undefined;
  },
  get error() {
    return syncError;
  },
  async startDirect(pairing: Pairing, remote: Invitation) {
    let installed = false;
    try {
      if (storageGeneration !== undefined || directPeer || pendingRevoke)
        throw new Error("Stop the current sync mode first.");
      if (pairing.chain !== remote.chain || pairing.key === remote.key)
        throw new Error("Wrong peer invitation.");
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
      localPeer = { chain: pairing.chain, key: pairing.key };
      await switchTo(attach, JSON.stringify(["chain", vaultChainProtocol, remote.chain]));
      if (!installed) throw new Error(syncError ?? "Direct sync could not start.");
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
  requestDirect() {
    if (directPeer && active && active.attach === requested) active.attachment.request?.();
  },
  async revokeDirect() {
    const retry = pendingRevoke;
    if (!retry && (!directPeer || !localPeer || storageGeneration !== undefined)) return;
    try {
      if (retry) {
        await retryRevoke(retry.local, retry.remote);
      } else if (directPeer && localPeer) {
        pendingRevoke = { local: localPeer, remote: directPeer };
        directPeer = undefined;
        directStatus = "stopped";
        await switchTo(undefined, undefined, undefined, true);
      }
      pendingRevoke = undefined;
    } catch (cause) {
      throw new Error("Direct sync stopped. Peer revocation is pending. Retry revocation.", {
        cause,
      });
    }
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
      generation === undefined ? undefined : sdk.storageSyncScope(),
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
