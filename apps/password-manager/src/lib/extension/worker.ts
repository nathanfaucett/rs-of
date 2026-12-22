import { createInactivityLock, type LockSettings } from "$lib/vault/lock";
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
  type PageAction,
  SaveOfferLifetimeMs,
  type SessionBinding,
  StaleSessionError,
} from "./protocol";
import { completeSignIn, signOut, startSignIn, syncState, wakeSync } from "./sync";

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

const LockAlarm = "vault-inactivity";
const GenerateCommand = "generate-password";
const inactivity = createInactivityLock(() => void lockSession().catch(() => {}));

function notifySessionChange() {
  void chrome.runtime.sendMessage({ type: "session:changed" }).catch(() => {});
}

function scheduleLockAlarm() {
  const deadline = inactivity.deadline();
  // Chromium can delay this wakeup. Only the in-memory deadline authorizes a lock.
  void (
    deadline === null
      ? chrome.alarms.clear(LockAlarm)
      : chrome.alarms.create(LockAlarm, { when: deadline, persistAcrossSessions: false })
  ).catch(() => {});
}

function startDeadline(settings: LockSettings | null) {
  if (settings) inactivity.start(settings);
  else inactivity.stop();
  scheduleLockAlarm();
}

function clearPendingSaves() {
  for (const tabId of pendingSaves.keys()) discardSave(tabId);
}

function invalidateTabs() {
  void chrome.tabs
    .query({})
    .then((tabs) => {
      for (const { id: tabId } of tabs) {
        if (tabId === undefined) continue;
        void chrome.action.setBadgeText({ tabId, text: "" }).catch(() => {});
        void chrome.tabs
          .sendMessage(tabId, { type: "page:invalidate" }, { frameId: 0 })
          .catch(() => {});
      }
    })
    .catch(() => {});
}

function lockSession() {
  return session.lockVault();
}

type Tab = chrome.runtime.MessageSender["tab"];
async function activeTab() {
  return (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0];
}

async function runPageAction(
  tab: Tab,
  action: (pageUrl: string) => PageAction,
  requireActive = false
) {
  if (tab?.id === undefined || tab.pendingUrl || !tab.url) throw new Error(MessageRefusedError);
  const page = webUrl(tab.url);
  if (!page) throw new Error(MessageRefusedError);
  const frame = await chrome.webNavigation.getFrame({ tabId: tab.id, frameId: 0 });
  const current = requireActive ? await activeTab() : await chrome.tabs.get(tab.id);
  if (
    !frame ||
    frame.url !== page.href ||
    frame.documentLifecycle !== "active" ||
    current?.id !== tab.id ||
    current.pendingUrl ||
    current.url !== page.href
  )
    throw new Error(MessageRefusedError);
  if (
    (await chrome.tabs.sendMessage(tab.id, action(page.href), { documentId: frame.documentId })) !==
    true
  )
    throw new Error(MessageRefusedError);
}

export function startExtensionWorker(): void {
  // A commit in any local vault database refreshes the popup list and snapshot.
  session.subscribeToCommits(notifySessionChange);
  session.subscribeToSessionChanges((settings) => {
    startDeadline(settings);
    clearPendingSaves();
    notifySessionChange();
    invalidateTabs();
  });
  invalidateTabs();
  chrome.runtime.onStartup.addListener(() => void wakeSync());
  chrome.alarms.onAlarm.addListener(({ name }) => {
    void wakeSync();
    if (!inactivity.check() && name === LockAlarm && inactivity.deadline() !== null) {
      scheduleLockAlarm();
    }
  });
  chrome.runtime.onSuspend.addListener(() => {
    inactivity.stop();
    clearPendingSaves();
    session.dispose();
  });
  chrome.runtime.onInstalled.addListener(() => {
    inactivity.check();
    chrome.contextMenus.create({
      id: GenerateCommand,
      title: "Generate password",
      contexts: ["editable"],
      documentUrlPatterns: ["http://*/*", "https://*/*"],
    });
  });
  chrome.commands.onCommand.addListener((command, tab) => {
    inactivity.activity();
    if (command === "fill-menu" || command === GenerateCommand) {
      void runPageAction(
        tab,
        (pageUrl) =>
          command === "fill-menu"
            ? { type: "page:menu", pageUrl }
            : { type: "page:generate", pageUrl, target: "focused" },
        true
      ).catch(() => {});
    }
  });
  chrome.contextMenus.onClicked.addListener((info, tab) => {
    inactivity.activity();
    if (
      info.menuItemId === GenerateCommand &&
      info.editable &&
      (info.frameId ?? 0) === 0 &&
      info.pageUrl === tab?.url
    ) {
      void runPageAction(tab, (pageUrl) => ({
        type: "page:generate",
        pageUrl,
        target: "context",
      })).catch(() => {});
    }
  });
  chrome.tabs.onRemoved.addListener((tabId) => {
    inactivity.check();
    discardSave(tabId);
  });
  chrome.tabs.onUpdated.addListener((tabId, { status, url }) => {
    inactivity.check();
    if (status === "loading" || url !== undefined) discardSave(tabId);
  });
  chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
    void answer(message, sender).then(sendResponse);
    // Every answer is asynchronous, so the message channel stays open.
    return true;
  });
}

async function answer(message: unknown, sender: chrome.runtime.MessageSender) {
  inactivity.check();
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
      const response = await autofill(request, sender);
      if (request.type === "autofill:saveConfirm") void wakeSync();
      return response;
    }
    if (!isExtensionPageSender(sender, chrome.runtime.id)) throw new Error(MessageRefusedError);
    if (
      request.type === "sync:callback" &&
      (sender.frameId !== 0 ||
        sender.url?.split(/[?#]/, 1)[0] !== chrome.runtime.getURL("callback.html"))
    ) {
      throw new Error(MessageRefusedError);
    }
    if ("binding" in request) requireBoundHandle(request.binding);
    const response = await operate(request);
    inactivity.check();
    if ("binding" in request) requireBoundHandle(request.binding);
    if (!request.type.startsWith("sync:")) void wakeSync();
    return response;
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

  if (request.type === "autofill:openUnlock") {
    const tab = await activeTab();
    if (tab?.id !== tabId || tab.pendingUrl || tab.url !== page.href || session.handle())
      throw new Error(MessageRefusedError);
    await chrome.windows.create({
      url: chrome.runtime.getURL("index.html"),
      type: "popup",
      width: 480,
      height: 600,
    });
    return respond(request.type, {});
  }

  if (
    request.type !== "autofill:saveDiscard" &&
    (request.type !== "autofill:matches" || request.fields)
  ) {
    inactivity.activity();
  }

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
      previous ? previous.id : crypto.randomUUID(),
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
  const generation = session.currentGeneration();
  const snapshot = await handle?.readItems();
  if (request.type === "autofill:fill") {
    const frame = await chrome.webNavigation.getFrame({ tabId, frameId: 0 });
    if (
      request.generation !== generation ||
      frame?.documentLifecycle !== "active" ||
      frame.documentId !== sender.documentId ||
      frame.url !== page.href ||
      (request.quick && (await activeTab())?.id !== tabId)
    )
      throw new Error(MessageRefusedError);
  }
  await checkTab(tabId, page, handle);
  if (generation !== session.currentGeneration()) throw new Error(MessageRefusedError);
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
    return respond(request.type, { locked: !handle, items, generation });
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
  inactivity.check();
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
  const generation = session.currentGeneration();
  if (request.type === "vault:lock") return respond(request.type, await lockSession());
  if (request.type === "sync:signout") {
    await Promise.all([lockSession(), signOut()]);
    return respond(request.type, {});
  }
  await session.start();
  inactivity.check();
  switch (request.type) {
    case "sync:status":
      return respond(request.type, syncState());
    case "sync:wake":
      await wakeSync();
      return respond(request.type, {});
    case "sync:signin":
      await startSignIn(request.node);
      return respond(request.type, {});
    case "sync:callback":
      await completeSignIn(request.url);
      return respond(request.type, {});
    case "session:activity":
      inactivity.activity();
      return respond(request.type, { unlocked: session.handle() !== null });
    case "popup:fill":
      inactivity.activity();
      await runPageAction(
        await activeTab(),
        (pageUrl) => {
          requireBoundHandle(request.binding);
          return {
            type: "page:fill",
            pageUrl,
            itemId: request.itemId,
            generation: request.binding.generation,
          };
        },
        true
      );
      return respond(request.type, {});
    case "session:status":
      return respond(request.type, await session.status());
    case "vault:create": {
      const status = await session.createVault(request.password, request.name, generation);
      return respond(request.type, status);
    }
    case "vault:unlock": {
      const vaults = await session.refreshVaults();
      const identity = vaults.find((vault) => vault.id === request.vaultId);
      if (!identity) throw new Error("Vault not found.");
      const status = await session.unlockVault(request.password, identity, generation);
      return respond(request.type, status);
    }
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
        ...(await session.status()),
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
      return respond(request.type, await requireBoundHandle(request.binding).readItems());
    case "vault:mutate": {
      const handle = requireBoundHandle(request.binding);
      await handle.mutateItems(request.mutation);
      return respond(request.type, await handle.readItems());
    }
    case "vault:loadSecrets":
      return respond(request.type, {
        secrets: await requireBoundHandle(request.binding).loadSecrets(),
      });
    case "vault:loadFolders":
      return respond(request.type, {
        folders: await requireBoundHandle(request.binding).loadFolders(),
      });
    case "vault:decryptSecret":
      return respond(request.type, {
        plaintext: await requireBoundHandle(request.binding).decryptSecret(request.secret),
      });
    case "vault:encryptAndStore":
      return respond(request.type, {
        secret: await requireBoundHandle(request.binding).encryptAndStore(request.plaintext),
      });
    case "vault:deleteSecret":
      await requireBoundHandle(request.binding).deleteSecret(request.id);
      return respond(request.type, {});
    case "vault:createFolder":
      return respond(request.type, {
        folder: await requireBoundHandle(request.binding).createFolder(request.name),
      });
    case "vault:renameFolder":
      await requireBoundHandle(request.binding).renameFolder(request.folderId, request.name);
      return respond(request.type, {});
    case "vault:moveItems":
      await requireBoundHandle(request.binding).moveItems(request.itemIds, request.folderId);
      return respond(request.type, {});
    case "vault:deleteFolder":
      await requireBoundHandle(request.binding).deleteFolder(request.folderId);
      return respond(request.type, {});
    case "vault:wrapVaultKey":
      return respond(request.type, {
        wrappedKey: await requireBoundHandle(request.binding).wrapVaultKey(request.memberPublicKey),
      });
    case "vault:exportBackup":
      return respond(request.type, {
        backup: await requireBoundHandle(request.binding).exportBackup(),
      });
    case "vault:loadLockSettings":
      return respond(request.type, {
        settings: await requireBoundHandle(request.binding).loadLockSettings(),
      });
    case "vault:saveLockSettings": {
      const confirmed = await session.saveLockSettings(request.settings);
      if (confirmed) startDeadline(confirmed);
      if (!confirmed) throw new Error(StaleSessionError);
      return respond(request.type, { settings: confirmed, applied: true });
    }
    case "vault:rewrapMasterPassword":
      await requireBoundHandle(request.binding).rewrapMasterPassword(
        request.currentPassword,
        request.newPassword
      );
      return respond(request.type, {});
    case "vault:invalidateItemsCache":
      requireBoundHandle(request.binding).invalidateItemsCache();
      return respond(request.type, {});
  }
}

function requireBoundHandle(binding: SessionBinding) {
  const handle = session.handle();
  if (handle?.id !== binding.vaultId || session.currentGeneration() !== binding.generation) {
    throw new Error(StaleSessionError);
  }
  return handle;
}

/** Validates the answer before it leaves the worker, so both ends share one shape. */
function respond(type: ExtensionRequest["type"], result: unknown): ExtensionResponse {
  return decodeResponse({ type, ...(result as Record<string, unknown>) });
}
