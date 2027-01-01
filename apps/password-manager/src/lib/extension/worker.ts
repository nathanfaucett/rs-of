import { createInactivityLock, type LockSettings } from "$lib/vault/lock";
import { constructSecret, createSecretDraft } from "$lib/vault/secrets/secret-draft";
import { webUrl } from "$lib/vault/secrets/web-url";
import { VaultSession, type VaultSessionStatus } from "$lib/vault/session";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
import type { ItemSnapshot, VaultHandleLike } from "$lib/vault/types";
import { matchAutofillItems } from "./autofill-match";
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
import { readUnlock, type UnlockCapability, writeUnlock } from "./unlock-store";

/**
 * The Manifest V3 background service worker of module type. It owns one vault
 * session for the extension origin, answers requests from the popup and the
 * content script, and reports commits to every extension surface.
 */
type AutofillRequest = Extract<ExtensionRequest, { type: `autofill:${string}` }>;
type PendingSave = {
  token: string | null;
  documentId: string;
  handle: VaultHandleLike;
  pageUrl: string;
  source: URL;
  actionUrl: string;
  sourceVerified: Promise<boolean>;
  stage: "source" | "navigating" | "redirected" | "confirming";
  redirectDeadline: number;
  username: string;
  password: string;
  previous?: { id: string; updatedAt: string } | null;
  expiresAt: number;
  timer: ReturnType<typeof setTimeout>;
};
// Submitted credentials exist only in worker memory until confirmation, dismissal, or expiry.
const SaveRedirectWindowMs = 5_000;
const pendingSaves = new Map<number, PendingSave>();

function discardSave(tabId: number): void {
  clearTimeout(pendingSaves.get(tabId)?.timer);
  pendingSaves.delete(tabId);
}

const LockAlarm = "vault-inactivity";
const GenerateCommand = "generate-password";
const inactivity = createInactivityLock(() => void lockSession().catch(() => {}));
const session = new VaultSession(() => inactivity.check(), true);
let capability: UnlockCapability | null = null;
let storageWrite = Promise.resolve();
let restoring: UnlockCapability | undefined;
let initialization: Promise<void> | undefined;

function persistUnlock(value: UnlockCapability | null) {
  capability = value;
  // A queued activity write must never land after a subsequent lock clears it.
  storageWrite = storageWrite.catch(() => {}).then(() => writeUnlock(value));
  void storageWrite.catch(() => {});
  return storageWrite;
}

async function activity() {
  const previous = inactivity.deadline();
  inactivity.activity();
  const deadline = inactivity.deadline();
  if (capability && deadline !== previous) {
    scheduleLockAlarm();
    await persistUnlock({ ...capability, deadline });
  }
}

function initializeUnlock() {
  initialization ??= restoreUnlock();
  return initialization;
}

async function restoreUnlock() {
  try {
    const saved = await readUnlock();
    if (!saved) return;
    if (saved.deadline !== null && Date.now() >= saved.deadline) {
      await persistUnlock(null);
      return;
    }
    await session.start();
    const active = saved.active;
    const identity =
      active &&
      (await session.refreshVaults()).find(
        (vault) => vault.id === active.vaultId && vault.databaseName === active.databaseName
      );
    if (active && !identity) throw new Error("Vault not found.");
    restoring = saved;
    const status = await session.resumeExtensionProfile(
      saved.profileKey,
      identity && active ? { identity, key: active.key } : undefined
    );
    await confirmActivation(status.generation);
  } catch {
    await lockSession();
  } finally {
    restoring = undefined;
  }
}

function notifySessionChange() {
  void chrome.runtime.sendMessage({ type: "session:changed" }).catch(() => {});
}

function scheduleLockAlarm() {
  const deadline = inactivity.deadline();
  // Chromium can delay this wakeup. The deadline, not the alarm, controls access.
  void (
    deadline === null
      ? chrome.alarms.clear(LockAlarm)
      : chrome.alarms.create(LockAlarm, { when: deadline, persistAcrossSessions: false })
  ).catch(() => {});
}

function startDeadline(settings: LockSettings | null, deadline?: number) {
  if (settings) inactivity.start(settings, deadline);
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

async function lockSession() {
  const status = await session.lockVault();
  await storageWrite;
  return status;
}

type Tab = chrome.runtime.MessageSender["tab"];
async function activeTab() {
  return (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0];
}

async function currentPage(tab: Tab, requireActive: boolean) {
  if (tab?.id === undefined || tab.pendingUrl || !tab.url) return null;
  const page = webUrl(tab.url);
  if (!page) return null;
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
    return null;
  return { tabId: tab.id, pageUrl: page.href, documentId: frame.documentId };
}

async function runPageAction(
  tab: Tab,
  action: (pageUrl: string) => PageAction,
  requireActive = false
) {
  const page = await currentPage(tab, requireActive);
  if (
    !page ||
    (await chrome.tabs.sendMessage(page.tabId, action(page.pageUrl), {
      documentId: page.documentId,
    })) !== true
  )
    throw new Error(MessageRefusedError);
}

export function startExtensionWorker(): void {
  // A commit in any local vault database refreshes the popup list and snapshot.
  session.subscribeToCommits(notifySessionChange);
  session.subscribeToSessionChanges((settings, profileUnlocked) => {
    if (profileUnlocked && settings) {
      const handle = session.handle();
      const previous = restoring ?? capability;
      if (
        (handle && handle.subject !== LOCAL_IDENTITY_SUBJECT) ||
        (previous && (previous.deadline === null) !== (settings.timeoutMinutes === 0))
      ) {
        void lockSession().catch(() => {});
        return;
      }
      const generation = session.currentGeneration();
      startDeadline(settings, previous?.deadline ?? undefined);
      if (session.currentGeneration() !== generation) return;
      if (restoring) capability = restoring;
      else
        persistUnlock({
          unlockId: previous?.unlockId ?? crypto.randomUUID(),
          profileKey: session.exportExtensionProfileKey(),
          active: handle && {
            vaultId: handle.id,
            databaseName: handle.databaseName,
            key: handle.exportResumeKey(),
          },
          deadline: inactivity.deadline(),
        });
    } else {
      startDeadline(null);
      persistUnlock(null);
    }
    clearPendingSaves();
    notifySessionChange();
    invalidateTabs();
  });
  invalidateTabs();
  chrome.runtime.onStartup.addListener(() => void wakeSync());
  chrome.alarms.onAlarm.addListener(({ name }) => {
    void wakeSync();
    if (name === LockAlarm) {
      void initializeUnlock()
        .then(() => {
          if (!inactivity.check() && inactivity.deadline() !== null) scheduleLockAlarm();
        })
        .catch(() => {});
    }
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
    if (command === "fill-menu" || command === GenerateCommand) {
      void initializeUnlock()
        .then(activity)
        .then(() =>
          runPageAction(
            tab,
            (pageUrl) =>
              command === "fill-menu"
                ? { type: "page:menu", pageUrl }
                : { type: "page:generate", pageUrl, target: "focused" },
            true
          )
        )
        .catch(() => {});
    }
  });
  chrome.contextMenus.onClicked.addListener((info, tab) => {
    if (
      info.menuItemId === GenerateCommand &&
      info.editable &&
      (info.frameId ?? 0) === 0 &&
      info.pageUrl === tab?.url
    ) {
      void initializeUnlock()
        .then(activity)
        .then(() =>
          runPageAction(tab, (pageUrl) => ({
            type: "page:generate",
            pageUrl,
            target: "context",
          }))
        )
        .catch(() => {});
    }
  });
  chrome.tabs.onRemoved.addListener((tabId) => {
    inactivity.check();
    discardSave(tabId);
  });
  const navigation = chrome.webNavigation;
  const discardOnNavigation = ({ tabId, frameId }: chrome.webNavigation.NavigationDetails) => {
    if (frameId === 0) discardSave(tabId);
  };
  navigation.onHistoryStateUpdated.addListener(discardOnNavigation);
  navigation.onReferenceFragmentUpdated.addListener(discardOnNavigation);
  navigation.onErrorOccurred.addListener(discardOnNavigation);
  navigation.onBeforeNavigate.addListener(({ tabId, frameId, url }) => {
    if (frameId !== 0) return;
    const pending = pendingSaves.get(tabId);
    if (!pending) return;
    if (
      pending.stage !== "source" ||
      Date.now() >= pending.redirectDeadline ||
      pending.actionUrl !== url
    ) {
      discardSave(tabId);
      return;
    }
    pending.stage = "navigating";
    pending.token = null;
  });
  navigation.onCommitted.addListener((details) => {
    const { tabId, frameId, url, documentId, documentLifecycle, transitionQualifiers } = details;
    if (frameId !== 0) return;
    const pending = pendingSaves.get(tabId);
    if (!pending) return;
    if (
      pending.stage !== "navigating" ||
      Date.now() >= pending.redirectDeadline ||
      webUrl(url)?.origin !== pending.source.origin ||
      documentId === pending.documentId ||
      documentLifecycle !== "active" ||
      details.transitionType !== "form_submit" ||
      !transitionQualifiers.includes("server_redirect") ||
      transitionQualifiers.some((qualifier) => qualifier !== "server_redirect")
    ) {
      discardSave(tabId);
      return;
    }
    pending.stage = "redirected";
    pending.pageUrl = url;
    pending.documentId = documentId;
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
    await initializeUnlock();
    inactivity.check();
    if (isAutofill(request)) {
      const generation = session.currentGeneration();
      const response = await autofill(request, sender);
      if (request.type === "autofill:fill") {
        inactivity.check();
        if (generation !== session.currentGeneration()) throw new Error(MessageRefusedError);
      }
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
    if ("binding" in request && "vaultId" in request.binding) requireBoundHandle(request.binding);
    const response = await operate(request);
    inactivity.check();
    if ("binding" in request && "vaultId" in request.binding) requireBoundHandle(request.binding);
    if (
      !request.type.startsWith("sync:") &&
      request.type !== "session:status" &&
      request.type !== "vault:confirmMasterPassword"
    ) {
      void wakeSync();
    }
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
    request.type !== "autofill:fill" &&
    request.type !== "autofill:saveConfirm" &&
    request.type !== "autofill:saveDiscard" &&
    request.type !== "autofill:saveResume" &&
    (request.type !== "autofill:matches" || request.fields)
  ) {
    await activity();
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
    if (request.type === "autofill:saveDiscard") {
      discardSave(tabId);
      return respond(request.type, {});
    }
    pending.stage = "confirming";
    pending.token = null;
    if (pending.previous === undefined || sender.documentLifecycle !== "active")
      throw new Error(MessageRefusedError);
    const snapshot = await pending.handle.readItems();
    const previous = savedLogin(pending.source, pending.username, snapshot);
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
      draft.uris = [{ uri: `${pending.source.origin}/`, match: "startsWith" }];
    }
    const result = constructSecret(
      previous,
      draft,
      previous ? previous.id : crypto.randomUUID(),
      new Date().toISOString()
    );
    if (!result.success) throw new Error(MessageRefusedError);
    await checkSavePage(tabId, page, pending, sender.documentId);
    await activity();
    await checkSavePage(tabId, page, pending, sender.documentId);
    discardSave(tabId);
    await pending.handle.encryptAndStore(
      JSON.stringify(choice ? { ...result.output, folderId: choice.folderId } : result.output)
    );
    return respond(request.type, {});
  }

  if (request.type === "autofill:saveOffer") {
    const action = webUrl(request.actionUrl);
    if (
      action?.origin !== page.origin ||
      !sender.documentId ||
      sender.documentLifecycle !== "active" ||
      !request.username.trim()
    )
      throw new Error(MessageRefusedError);
    discardSave(tabId);
    const handle = session.handle();
    if (!handle) return respond(request.type, { offer: null });
    const now = Date.now();
    const pending: PendingSave = {
      token: null,
      documentId: sender.documentId,
      handle,
      pageUrl: page.href,
      source: page,
      actionUrl: action.href,
      sourceVerified: chrome.webNavigation.getFrame({ tabId, frameId: 0 }).then(
        (frame) =>
          frame !== null &&
          frame.documentId === sender.documentId &&
          frame.url === page.href &&
          frame.documentLifecycle === "active",
        () => false
      ),
      stage: "source",
      redirectDeadline: now + SaveRedirectWindowMs,
      username: request.username,
      password: request.password,
      expiresAt: now + SaveOfferLifetimeMs,
      timer: setTimeout(() => discardSave(tabId), SaveOfferLifetimeMs),
    };
    // Register before reading the vault: the form can navigate immediately.
    pendingSaves.set(tabId, pending);
    return respond(request.type, {
      offer: await prepareSaveOffer(tabId, page, pending, sender.documentId),
    });
  }
  if (request.type === "autofill:saveResume") {
    const pending = pendingSaves.get(tabId);
    if (
      sender.documentLifecycle !== "active" ||
      pending?.stage !== "redirected" ||
      pending.documentId !== sender.documentId ||
      pending.pageUrl !== page.href ||
      pending.token
    )
      return respond(request.type, { resumed: null });
    const offer = await prepareSaveOffer(tabId, page, pending, sender.documentId);
    return respond(request.type, {
      resumed: offer && { offer, username: pending.username, expiresAt: pending.expiresAt },
    });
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
  await activity();
  await checkTab(tabId, page, handle);
  return respond(request.type, {
    credentials: {
      username: request.fields.username ? (item.username ?? null) : null,
      password: item.secret,
    },
  });
}

async function checkSavePage(tabId: number, page: URL, pending: PendingSave, documentId?: string) {
  const current = await currentPage(await chrome.tabs.get(tabId), false);
  inactivity.check();
  if (
    current?.documentId !== documentId ||
    current?.pageUrl !== page.href ||
    pending.documentId !== documentId ||
    pending.stage === "navigating" ||
    pendingSaves.get(tabId) !== pending ||
    pending.expiresAt <= Date.now() ||
    session.handle() !== pending.handle
  )
    throw new Error(MessageRefusedError);
}

async function prepareSaveOffer(
  tabId: number,
  page: URL,
  pending: PendingSave,
  documentId?: string
) {
  if (!(await pending.sourceVerified)) {
    if (pendingSaves.get(tabId) === pending) discardSave(tabId);
    return null;
  }
  const snapshot = await pending.handle.readItems();
  await checkSavePage(tabId, page, pending, documentId);
  if (pending.token) return null;
  const previous = savedLogin(pending.source, pending.username, snapshot);
  if (
    previous?.secret === pending.password ||
    (pending.previous !== undefined &&
      (previous?.id !== pending.previous?.id ||
        previous?.updatedAt !== pending.previous?.updatedAt))
  ) {
    discardSave(tabId);
    return null;
  }
  pending.previous = previous && { id: previous.id, updatedAt: previous.updatedAt };
  const token = crypto.randomUUID();
  pending.token = token;
  return previous
    ? { kind: "update" as const, token }
    : { kind: "new" as const, token, folders: snapshot.folders };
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
  if (request.type === "vault:confirmMasterPassword") {
    await requireBoundHandle(request.binding).confirmMasterPassword(request.password);
    return respond(request.type, {});
  }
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
      if (!capability || request.binding.generation !== session.currentGeneration()) {
        throw new Error(StaleSessionError);
      }
      await activity();
      await confirmActivation(request.binding.generation);
      return respond(request.type, { unlocked: session.handle() !== null });
    case "popup:matches": {
      const tab = await activeTab();
      const snapshot = await requireBoundHandle(request.binding).readItems();
      const page = await currentPage(tab, true);
      return respond(request.type, {
        items: page ? matchAutofillItems(page.pageUrl, snapshot.items) : [],
      });
    }
    case "popup:fill":
      await activity();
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
    case "session:status": {
      await session.checkForLocalCommits();
      const status = await session.status();
      return status.profileUnlocked
        ? activationResponse(request.type, status)
        : respond(request.type, status);
    }
    case "vault:setup":
      return activationResponse(
        request.type,
        await session.setupMasterPassword(request.password, generation)
      );
    case "vault:unlock":
      return activationResponse(
        request.type,
        await session.unlockProfile(request.password, generation)
      );
    case "vault:create":
      return activationResponse(request.type, await session.createVault(request.name, generation));
    case "vault:select": {
      const identity = (await session.refreshVaults()).find(
        (vault) => vault.id === request.vaultId
      );
      if (!identity) throw new Error("Vault not found.");
      return activationResponse(request.type, await session.selectVault(identity, generation));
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
    case "vault:loadLockSettings":
      return respond(request.type, {
        settings: await requireBoundHandle(request.binding).loadLockSettings(),
      });
    case "vault:saveLockSettings": {
      requireBoundHandle(request.binding);
      const confirmed = await session.saveLockSettings(request.settings);
      if (!confirmed || !capability) throw new Error(StaleSessionError);
      startDeadline(confirmed);
      persistUnlock({ ...capability, deadline: inactivity.deadline() });
      await confirmActivation(generation);
      return respond(request.type, { settings: confirmed, applied: true });
    }
    case "vault:rewrapMasterPassword":
      requireBoundHandle(request.binding);
      await session.changeMasterPassword(request.currentPassword, request.newPassword);
      if (!capability || generation !== session.currentGeneration())
        throw new Error(StaleSessionError);
      await persistUnlock({ ...capability, profileKey: session.exportExtensionProfileKey() });
      return respond(request.type, {});
    case "vault:invalidateItemsCache":
      requireBoundHandle(request.binding).invalidateItemsCache();
      return respond(request.type, {});
  }
}

async function activationResponse(type: ExtensionRequest["type"], status: VaultSessionStatus) {
  await confirmActivation(status.generation);
  if (!capability) throw new Error(StaleSessionError);
  return respond(type, { ...status, unlockId: capability.unlockId });
}

async function confirmActivation(generation: string) {
  try {
    await storageWrite;
  } catch (error) {
    if (generation === session.currentGeneration()) await lockSession();
    throw error;
  }
  inactivity.check();
  if (generation !== session.currentGeneration()) throw new Error(StaleSessionError);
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
