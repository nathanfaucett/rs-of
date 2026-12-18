import { DEFAULT_LOCK_SETTINGS } from "$lib/vault/lock";
import { VaultSession } from "$lib/vault/session";
import {
  decodeRequest,
  decodeResponse,
  type ExtensionRequest,
  type ExtensionResponse,
  encodeFailure,
  isExtensionPageSender,
  isExtensionSender,
  MessageRefusedError,
} from "./protocol";

/**
 * The Manifest V3 background service worker of module type. It owns one vault
 * session for the extension origin, answers requests from the popup and the
 * content script, and reports commits to every extension surface. The session
 * lives in worker memory only, so it ends when the worker is evicted.
 */
const session = new VaultSession();

export function startExtensionWorker(): void {
  // A commit in any local vault database refreshes the popup list and snapshot.
  session.subscribeToCommits(() => chrome.runtime.sendMessage({ type: "session:changed" }));
  chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
    void answer(message, sender).then(sendResponse);
    // Every answer is asynchronous, so the message channel stays open.
    return true;
  });
}

async function answer(message: unknown, sender: chrome.runtime.MessageSender) {
  if (!isExtensionSender(sender, chrome.runtime.id))
    return encodeFailure(new Error(MessageRefusedError));
  let request: ExtensionRequest;
  try {
    request = decodeRequest(message);
  } catch (error) {
    return encodeFailure(error);
  }
  if (request.type !== "session:status" && !isExtensionPageSender(sender, chrome.runtime.id)) {
    return encodeFailure(new Error(MessageRefusedError));
  }
  try {
    return await operate(request);
  } catch (error) {
    return encodeFailure(error);
  }
}

async function operate(request: ExtensionRequest): Promise<ExtensionResponse> {
  await session.start();
  switch (request.type) {
    case "session:status":
      return respond(request.type, await session.status());
    case "vault:create":
      return respond(request.type, await session.createVault(request.password, request.name));
    case "vault:unlock": {
      const vaults = await session.refreshVaults();
      const identity = vaults.find((vault) => vault.id === request.vaultId);
      if (!identity) throw new Error("Vault not found.");
      return respond(request.type, await session.unlockVault(request.password, identity));
    }
    case "vault:lock":
      return respond(request.type, await session.lockVault());
    case "vault:prepareRestore": {
      const prepared = await session.prepareRestore(request.password, request.backup);
      return respond(request.type, {
        id: prepared.id,
        label: prepared.label,
        recordCount: prepared.recordCount,
      });
    }
    case "vault:restore": {
      const restored = await session.confirmRestore();
      return respond(request.type, {
        vaults: await session.refreshVaults(),
        unlocked: null,
        lockSettings: null,
        restored: {
          id: restored.id,
          label: restored.label,
          status: "ready",
          databaseName: restored.databaseName,
          ...(restored.subject ? { subject: restored.subject } : {}),
        },
      });
    }
    case "vault:snapshot":
      return respond(request.type, await unlockedHandle().readItems());
    case "vault:mutate": {
      const handle = unlockedHandle();
      await handle.mutateItems(request.mutation);
      return respond(request.type, await handle.readItems());
    }
    case "vault:loadSecrets":
      return respond(request.type, { secrets: await unlockedHandle().loadSecrets() });
    case "vault:loadFolders":
      return respond(request.type, { folders: await unlockedHandle().loadFolders() });
    case "vault:decryptSecret":
      return respond(request.type, {
        plaintext: await unlockedHandle().decryptSecret(request.secret),
      });
    case "vault:encryptAndStore":
      return respond(request.type, {
        secret: await unlockedHandle().encryptAndStore(request.plaintext),
      });
    case "vault:deleteSecret":
      await unlockedHandle().deleteSecret(request.id);
      return respond(request.type, {});
    case "vault:createFolder":
      return respond(request.type, { folder: await unlockedHandle().createFolder(request.name) });
    case "vault:renameFolder":
      await unlockedHandle().renameFolder(request.folderId, request.name);
      return respond(request.type, {});
    case "vault:moveItems":
      await unlockedHandle().moveItems(request.itemIds, request.folderId);
      return respond(request.type, {});
    case "vault:deleteFolder":
      await unlockedHandle().deleteFolder(request.folderId);
      return respond(request.type, {});
    case "vault:wrapVaultKey":
      return respond(request.type, {
        wrappedKey: await unlockedHandle().wrapVaultKey(request.memberPublicKey),
      });
    case "vault:exportBackup":
      return respond(request.type, { backup: await unlockedHandle().exportBackup() });
    case "vault:loadLockSettings":
      return respond(request.type, { settings: await unlockedHandle().loadLockSettings() });
    case "vault:saveLockSettings": {
      const confirmed = await session.saveLockSettings(request.settings);
      const settings = confirmed ?? (await session.status()).lockSettings ?? DEFAULT_LOCK_SETTINGS;
      return respond(request.type, { settings, applied: confirmed !== null });
    }
    case "vault:rewrapMasterPassword":
      await unlockedHandle().rewrapMasterPassword(request.currentPassword, request.newPassword);
      return respond(request.type, {});
    case "vault:invalidateItemsCache":
      unlockedHandle().invalidateItemsCache();
      return respond(request.type, {});
  }
}

function unlockedHandle() {
  const handle = session.handle();
  if (!handle) throw new Error("The vault is locked.");
  return handle;
}

/** Validates the answer before it leaves the worker, so both ends share one shape. */
function respond(type: ExtensionRequest["type"], result: unknown): ExtensionResponse {
  return decodeResponse({ type, ...(result as Record<string, unknown>) });
}
