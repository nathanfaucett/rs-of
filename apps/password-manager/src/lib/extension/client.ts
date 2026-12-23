import type { VaultHandleLike } from "$lib/vault/types";
import type { VaultIdentity } from "$lib/vault/vault";
import type { AutofillItemSummary } from "./autofill-match";
import {
  type BoundRequest,
  decodeNotice,
  decodeRequest,
  decodeResponse,
  type ExtensionNotice,
  type ExtensionRequest,
  isExtensionSender,
  MessageRefusedError,
  type ResponsePayload,
  type SessionBinding,
  StaleSessionError,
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
type Unbound<T> = T extends BoundRequest ? Omit<T, "binding"> : never;

// Svelte can proxy the handle object. Its fill function keeps the session identity.
export const popupMatches = new WeakMap<
  NonNullable<VaultHandleLike["quickFill"]>,
  () => Promise<AutofillItemSummary[]>
>();

export function workerVaultHandle(
  identity: VaultIdentity,
  binding: SessionBinding,
  onStale: () => void
): VaultHandleLike {
  let retired = false;
  async function request<T extends Unbound<BoundRequest>>(
    message: T
  ): Promise<ResponsePayload<T["type"]>> {
    if (retired) throw new Error(StaleSessionError);
    try {
      const answer = await sendRequest({ ...message, binding } as BoundRequest);
      if (retired) throw new Error(StaleSessionError);
      return answer as ResponsePayload<T["type"]>;
    } catch (error) {
      if (!retired && error instanceof Error && error.message === StaleSessionError) onStale();
      throw error;
    }
  }

  const quickFill = async (itemId: string) => {
    await request({ type: "popup:fill", itemId });
  };
  popupMatches.set(quickFill, async () => (await request({ type: "popup:matches" })).items);
  return {
    id: identity.id,
    name: identity.label,
    databaseName: identity.databaseName,
    // Commits arrive as worker notices; the page layer announces them.
    onCommit: () => () => {},
    loadSecrets: async () => (await request({ type: "vault:loadSecrets" })).secrets,
    loadFolders: async () => (await request({ type: "vault:loadFolders" })).folders,
    async readItems() {
      const { items, folders } = await request({ type: "vault:snapshot" });
      return { items, folders };
    },
    async prepareItems() {
      const { items, folders } = await request({ type: "vault:snapshot" });
      return { items, folders };
    },
    async mutateItems(mutation) {
      await request({ type: "vault:mutate", mutation });
    },
    invalidateItemsCache() {
      void request({ type: "vault:invalidateItemsCache" }).catch(() => {
        // The worker refreshes its own snapshot on the next commit.
      });
    },
    createFolder: async (name) => (await request({ type: "vault:createFolder", name })).folder,
    renameFolder: async (folderId, name) => {
      await request({ type: "vault:renameFolder", folderId, name });
    },
    moveItems: async (itemIds, folderId) => {
      await request({ type: "vault:moveItems", itemIds, folderId });
    },
    deleteFolder: async (folderId) => {
      await request({ type: "vault:deleteFolder", folderId });
    },
    decryptSecret: async (secret) =>
      (await request({ type: "vault:decryptSecret", secret })).plaintext,
    encryptAndStore: async (plaintext) =>
      (await request({ type: "vault:encryptAndStore", plaintext })).secret,
    deleteSecret: async (id) => {
      await request({ type: "vault:deleteSecret", id });
    },
    wrapVaultKey: async (memberPublicKey) =>
      (await request({ type: "vault:wrapVaultKey", memberPublicKey })).wrappedKey,
    confirmMasterPassword: async (password) => {
      await request({ type: "vault:confirmMasterPassword", password });
    },
    exportBackup: async () => (await request({ type: "vault:exportBackup" })).backup,
    loadLockSettings: async () => (await request({ type: "vault:loadLockSettings" })).settings,
    saveLockSettings: async (settings) =>
      (await request({ type: "vault:saveLockSettings", settings })).settings,
    rewrapMasterPassword: async (currentPassword, newPassword) => {
      await request({ type: "vault:rewrapMasterPassword", currentPassword, newPassword });
    },
    quickFill,
    async close() {
      retired = true;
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
