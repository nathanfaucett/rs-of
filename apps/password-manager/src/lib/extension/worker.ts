import { DEFAULT_LOCK_SETTINGS } from "$lib/vault/lock";
import { constructSecret, createSecretDraft } from "$lib/vault/secrets/secret-draft";
import { VaultSession } from "$lib/vault/session";
import type { ItemSnapshot, VaultHandleLike } from "$lib/vault/types";
import { matchAutofillItems, webUrl } from "./autofill-match";
import {
  decodeRequest,
  decodeResponse,
  type ExtensionRequest,
  type ExtensionResponse,
  encodeFailure,
  isExtensionPageSender,
  isExtensionSender,
  MessageRefusedError,
  SaveOfferLifetimeMs,
} from "./protocol";

/**
 * The Manifest V3 background service worker of module type. It owns one vault
 * session for the extension origin, answers requests from the popup and the
 * content script, and reports commits to every extension surface. The session
 * lives in worker memory only, so it ends when the worker is evicted.
 */
const session = new VaultSession();
type AutofillRequest = Extract<ExtensionRequest, { type: `autofill:${string}` }>;
type PendingSave = {
  token: string;
  documentId: string;
  handle: VaultHandleLike;
  pageUrl: string;
  username: string;
  password: string;
  previous: { id: string; updatedAt: string } | null;
  expiresAt: number;
  timer: ReturnType<typeof setTimeout>;
};
// Submitted credentials exist only in worker memory until confirmation, dismissal, or expiry.
const pendingSaves = new Map<number, PendingSave>();

function discardSave(tabId: number): void {
  clearTimeout(pendingSaves.get(tabId)?.timer);
  pendingSaves.delete(tabId);
}

export function startExtensionWorker(): void {
  // A commit in any local vault database refreshes the popup list and snapshot.
  session.subscribeToCommits(() => {
    void chrome.runtime.sendMessage({ type: "session:changed" }).catch(() => {});
  });
  chrome.tabs.onRemoved.addListener(discardSave);
  chrome.tabs.onUpdated.addListener((tabId, { status, url }) => {
    if (status === "loading" || url !== undefined) discardSave(tabId);
  });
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
  try {
    if (isAutofill(request)) {
      return await autofill(request, sender);
    }
    if (!isExtensionPageSender(sender, chrome.runtime.id)) throw new Error(MessageRefusedError);
    return await operate(request);
  } catch (error) {
    return encodeFailure(
      request.type.startsWith("autofill:") ? new Error(MessageRefusedError) : error
    );
  }
}

function isAutofill(request: ExtensionRequest): request is AutofillRequest {
  return request.type.startsWith("autofill:");
}

async function autofill(
  request: AutofillRequest,
  sender: chrome.runtime.MessageSender
): Promise<ExtensionResponse> {
  const page = webUrl(request.pageUrl);
  const tabId = sender.tab?.id;
  if (
    !page ||
    tabId === undefined ||
    sender.frameId !== 0 ||
    sender.origin !== page.origin ||
    sender.url !== page.href ||
    sender.tab?.url !== page.href ||
    ("fields" in request &&
      request.fields &&
      (request.fields.password.type !== "password" || request.fields.username?.type === "password"))
  )
    throw new Error(MessageRefusedError);

  if (request.type === "autofill:saveDiscard" || request.type === "autofill:saveConfirm") {
    const pending = pendingSaves.get(tabId);
    if (
      !pending ||
      pending.token !== request.token ||
      pending.documentId !== sender.documentId ||
      pending.pageUrl !== page.href
    )
      throw new Error(MessageRefusedError);
    discardSave(tabId);
    if (request.type === "autofill:saveDiscard") return respond(request.type, {});
    if (pending.expiresAt <= Date.now() || sender.documentLifecycle !== "active")
      throw new Error(MessageRefusedError);
    const snapshot = await pending.handle.readItems();
    const previous = savedLogin(page, pending.username, snapshot);
    const { choice } = request;
    if (
      (previous?.id ?? null) !== (pending.previous?.id ?? null) ||
      previous?.updatedAt !== pending.previous?.updatedAt ||
      (previous ? choice !== null : !choice?.name.trim()) ||
      (choice?.folderId && !snapshot.folders.some(({ id }) => id === choice.folderId))
    )
      throw new Error(MessageRefusedError);
    const draft = createSecretDraft(previous);
    draft.secret = pending.password;
    draft.username = pending.username;
    if (choice) {
      draft.name = choice.name.trim();
      draft.uris = [{ uri: `${page.origin}/`, match: "startsWith" }];
    }
    const result = constructSecret(
      previous,
      draft,
      previous?.id ?? crypto.randomUUID(),
      new Date().toISOString()
    );
    if (!result.success) throw new Error(MessageRefusedError);
    await checkTab(tabId, page, pending.handle);
    await pending.handle.encryptAndStore(
      JSON.stringify(choice ? { ...result.output, folderId: choice.folderId } : result.output)
    );
    return respond(request.type, {});
  }

  await session.start();
  const handle = session.handle();
  const snapshot = await handle?.readItems();
  await checkTab(tabId, page, handle);
  if (request.type === "autofill:saveOffer") {
    if (!sender.documentId || sender.documentLifecycle !== "active" || !request.username.trim())
      throw new Error(MessageRefusedError);
    discardSave(tabId);
    if (!handle || !snapshot) return respond(request.type, { offer: null });
    const previous = savedLogin(page, request.username, snapshot);
    if (previous?.secret === request.password) return respond(request.type, { offer: null });
    const token = crypto.randomUUID();
    pendingSaves.set(tabId, {
      token,
      documentId: sender.documentId,
      handle,
      pageUrl: page.href,
      username: request.username,
      password: request.password,
      previous: previous && { id: previous.id, updatedAt: previous.updatedAt },
      expiresAt: Date.now() + SaveOfferLifetimeMs,
      timer: setTimeout(() => discardSave(tabId), SaveOfferLifetimeMs),
    });
    const offer = previous
      ? { kind: "update", token }
      : { kind: "new", token, folders: snapshot.folders };
    return respond(request.type, { offer });
  }
  const items = matchAutofillItems(page.href, snapshot?.items ?? []);
  if (request.type === "autofill:matches") {
    void chrome.action
      .setBadgeText({ tabId, text: items.length ? String(items.length) : "" })
      .catch(() => {});
    return respond(request.type, { locked: !handle, items });
  }
  const item = items.some(({ id }) => id === request.itemId)
    ? snapshot?.items.find(({ id }) => id === request.itemId)
    : undefined;
  if (item?.kind !== "login" || !item.secret) throw new Error(MessageRefusedError);
  return respond(request.type, {
    credentials: {
      username: request.fields.username ? (item.username ?? null) : null,
      password: item.secret,
    },
  });
}

async function checkTab(tabId: number, page: URL, handle: VaultHandleLike | null) {
  const tab = await chrome.tabs.get(tabId);
  if (tab.pendingUrl || tab.url !== page.href || session.handle() !== handle)
    throw new Error(MessageRefusedError);
}

function savedLogin(page: URL, username: string, snapshot: ItemSnapshot) {
  const candidates = matchAutofillItems(
    page.href,
    snapshot.items.flatMap((item) =>
      item.kind === "login" && item.username === username
        ? [{ ...item, uris: item.uris.filter(({ uri }) => webUrl(uri)?.origin === page.origin) }]
        : []
    )
  );
  if (candidates.length > 1) throw new Error(MessageRefusedError);
  const item = snapshot.items.find(({ id }) => id === candidates[0]?.id);
  return item?.kind === "login" ? item : null;
}

async function operate(
  request: Exclude<ExtensionRequest, { type: `autofill:${string}` }>
): Promise<ExtensionResponse> {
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
      for (const tabId of pendingSaves.keys()) discardSave(tabId);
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
