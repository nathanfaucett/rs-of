import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";
import {
  decodeNotice,
  decodeRequest,
  decodeResponse,
  type ExtensionNotice,
  type ExtensionRequest,
  isExtensionSender,
  MessageRefusedError,
  type ResponsePayload,
} from "./protocol";

/** True when this context runs inside the extension and can reach the worker. */
export function hasExtensionRuntime(): boolean {
  return typeof chrome !== "undefined" && typeof chrome?.runtime?.id === "string";
}

/**
 * Sends one request to the background service worker and validates its answer.
 * A refused message, a failed request, and an answer of another shape are
 * errors, so no page can read vault data from a wrong answer.
 */
export async function sendRequest<T extends ExtensionRequest>(
  request: T
): Promise<ResponsePayload<T["type"]>> {
  const answer = decodeResponse(await sendMessage(decodeRequest(request)));
  if ("ok" in answer) throw new Error(answer.error);
  if (answer.type !== request.type) throw new Error(MessageRefusedError);
  return answer as ResponsePayload<T["type"]>;
}

/** Subscribes to the one-way notices that the worker broadcasts to its surfaces. */
export function listenToWorker(listener: (notice: ExtensionNotice) => void): () => void {
  // The notice is one-way, so this listener never answers and keeps no channel open.
  const onMessage = (
    message: unknown,
    sender: chrome.runtime.MessageSender
  ): boolean | undefined => {
    if (isExtensionSender(sender, chrome.runtime.id)) {
      try {
        listener(decodeNotice(message));
      } catch {
        // A message that is not a notice belongs to another surface.
      }
    }
    return undefined;
  };
  chrome.runtime.onMessage.addListener(onMessage);
  return () => chrome.runtime.onMessage.removeListener(onMessage);
}

/**
 * A vault handle that talks to the worker. The handle holds no key and opens no
 * database: every operation is one request, and every answer is validated.
 */
export function workerVaultHandle(identity: VaultIdentity): VaultHandleLike {
  return {
    id: identity.id,
    name: identity.label,
    databaseName: identity.databaseName,
    // Commits arrive as worker notices; the page layer announces them.
    onCommit: () => () => {},
    loadSecrets: async () => (await sendRequest({ type: "vault:loadSecrets" })).secrets,
    loadFolders: async () => (await sendRequest({ type: "vault:loadFolders" })).folders,
    async readItems() {
      const { items, folders } = await sendRequest({ type: "vault:snapshot" });
      return { items, folders };
    },
    async prepareItems() {
      const { items, folders } = await sendRequest({ type: "vault:snapshot" });
      return { items, folders };
    },
    async mutateItems(mutation) {
      await sendRequest({ type: "vault:mutate", mutation });
    },
    invalidateItemsCache() {
      void sendRequest({ type: "vault:invalidateItemsCache" }).catch(() => {
        // The worker refreshes its own snapshot on the next commit.
      });
    },
    createFolder: async (name) => (await sendRequest({ type: "vault:createFolder", name })).folder,
    renameFolder: async (folderId, name) => {
      await sendRequest({ type: "vault:renameFolder", folderId, name });
    },
    moveItems: async (itemIds, folderId) => {
      await sendRequest({ type: "vault:moveItems", itemIds, folderId });
    },
    deleteFolder: async (folderId) => {
      await sendRequest({ type: "vault:deleteFolder", folderId });
    },
    decryptSecret: async (secret) =>
      (await sendRequest({ type: "vault:decryptSecret", secret })).plaintext,
    encryptAndStore: async (plaintext) =>
      (await sendRequest({ type: "vault:encryptAndStore", plaintext })).secret,
    deleteSecret: async (id) => {
      await sendRequest({ type: "vault:deleteSecret", id });
    },
    wrapVaultKey: async (memberPublicKey) =>
      (await sendRequest({ type: "vault:wrapVaultKey", memberPublicKey })).wrappedKey,
    exportBackup: async () => (await sendRequest({ type: "vault:exportBackup" })).backup,
    loadLockSettings: async () => (await sendRequest({ type: "vault:loadLockSettings" })).settings,
    saveLockSettings: async (settings) =>
      (await sendRequest({ type: "vault:saveLockSettings", settings })).settings,
    rewrapMasterPassword: async (currentPassword, newPassword) => {
      await sendRequest({ type: "vault:rewrapMasterPassword", currentPassword, newPassword });
    },
    async close() {
      // The worker session owns the handle; the page holds no reference to close.
    },
  };
}

function sendMessage(message: unknown): Promise<unknown> {
  return new Promise((resolve, reject) => {
    chrome.runtime.sendMessage(message, (response: unknown) => {
      const failure = chrome.runtime.lastError;
      if (failure) reject(new Error(failure.message ?? MessageRefusedError));
      else resolve(response);
    });
  });
}
