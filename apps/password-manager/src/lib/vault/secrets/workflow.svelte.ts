import { CommitError } from "@ofsdk/sql";
import { SvelteDate } from "svelte/reactivity";
import * as v from "valibot";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { VaultHandleLike } from "$lib/vault/types";
import { type Folder, StaleItemMutationError } from "../folder";
import { type Secret, SecretSchema, secretKindLabels } from "./secret";

import {
  constructSecret,
  createSecretDraft,
  type EditableKind,
  type EditableSecret,
  type SecretDraft,
} from "./secret-draft";

class UnacknowledgedStorageWriteError extends Error {
  constructor() {
    super("Save is unconfirmed. Save again to check the stored item.");
    this.name = "UnacknowledgedStorageWriteError";
  }
}

export function createLocalSecretWorkflow({ vault }: { vault: VaultHandleLike }) {
  let items = $state.raw<Secret[]>([]);
  let folders = $state.raw<Folder[]>([]);
  let folderFilter = $state("all");
  let editor = $state<{
    record: EditableSecret | null;
    draft: SecretDraft;
    confirmPassword: string;
  } | null>(null);
  let pendingSave: EditableSecret | null = null;
  let selectedId = $state<string | null>(null);
  let ready = $state(false);
  let loadError = $state<string | null>(null);
  let error = $state<string | null>(null);
  let notice = $state("");
  let busy = $state(false);
  let refreshing = $state(false);
  let active = $state(true);
  let refreshGeneration = 0;

  const dirty = $derived(
    !!editor &&
      (JSON.stringify(editor.draft) !==
        JSON.stringify(createSecretDraft(editor.record, editor.draft.kind)) ||
        editor.confirmPassword !== initialConfirmation(editor.record))
  );
  const detail = $derived(
    active && ready && !loadError
      ? (items.find((record) => record.id === selectedId && !record.deletedAt) ?? null)
      : null
  );

  async function refreshData(): Promise<boolean> {
    if (!active) return false;
    const generation = refreshGeneration;
    try {
      const snapshot = await vault.readItems();
      if (!active || generation !== refreshGeneration) return false;
      items = snapshot.items;
      folders = snapshot.folders;
      ready = true;
      loadError = null;
      if (
        folderFilter !== "all" &&
        folderFilter !== "unfiled" &&
        !folders.some((folder) => folder.id === folderFilter)
      )
        folderFilter = "unfiled";
      return true;
    } catch (cause) {
      if (active && generation === refreshGeneration && !pendingSave) loadError = message(cause);
      return false;
    }
  }

  let unsubscribeCommit = () => {};
  let unsubscribeRetirement = () => {};

  function dispose() {
    if (!active) return;
    active = false;
    refreshGeneration++;
    busy = false;
    refreshing = false;
    ready = false;
    loadError = null;
    items = [];
    folders = [];
    folderFilter = "all";
    selectedId = null;
    editor = null;
    pendingSave = null;
    error = null;
    notice = "";
    unsubscribeCommit();
    unsubscribeRetirement();
  }

  unsubscribeCommit = vaultStateModule.subscribeToCommits(() => {
    void refreshData();
  });
  unsubscribeRetirement = vaultStateModule.subscribeToVaultRetirements((retiredVault) => {
    if (retiredVault === vault) dispose();
  });
  void refreshData();
  function initialConfirmation(record: EditableSecret | null) {
    return record?.kind === "login" ? (record.secret ?? "") : "";
  }
  function edit(value: Secret | null = null, kind: EditableKind = "login") {
    if (!canEdit()) return;
    if (value?.deletedAt) return;
    const record = value ? v.parse(SecretSchema, value) : null;
    selectedId = record?.id ?? null;
    const draft = createSecretDraft(record, kind);
    // Pre-fill confirm password when editing an existing login
    pendingSave = null;
    editor = {
      record,
      draft,
      confirmPassword: initialConfirmation(record),
    };
    error = null;
    notice = "";
  }
  function canEdit() {
    return active && !busy && !loadError && ready;
  }
  async function folderAction(action: () => Promise<unknown>, success: string) {
    if (!canEdit()) return;
    busy = true;
    editor = null;
    pendingSave = null;
    error = null;
    notice = "";
    try {
      await action();
      if (!active) return;
      await refreshData();
      if (!active) return;
      notice = success;
    } catch (cause) {
      if (!active) return;
      error = message(cause);
      await refreshData();
    } finally {
      if (active) busy = false;
    }
  }
  async function changeTrash(value: Secret, action: "trash" | "restore" | "purge") {
    if (!canEdit()) return;
    const current = items.find((record) => record.id === value.id);
    if (!current || (action === "trash" ? !!current.deletedAt : !current.deletedAt)) return;
    error = null;
    notice = "";
    busy = true;
    editor = null;
    selectedId = null;
    let expected: Secret | null = null;
    try {
      if (action === "purge") {
        await vault.deleteSecret(current.id);
      } else {
        expected =
          action === "trash"
            ? { ...current, deletedAt: new SvelteDate().toISOString() }
            : {
                ...current,
                deletedAt: undefined,
                ...(current.folderId != null &&
                !folders.some((folder) => folder.id === current.folderId)
                  ? { folderId: null }
                  : {}),
              };
        await vault.encryptAndStore(JSON.stringify(expected));
      }
      if (!active) return;
      if (!(await refreshData()))
        throw new Error(
          "Write outcome could not be reconciled. Refresh and verify before retrying."
        );
      if (!active) return;
      const stored = items.find((record) => record.id === current.id);
      if (action === "purge" ? stored !== undefined : !expected || !sameSecret(stored, expected))
        throw new UnacknowledgedStorageWriteError();
      notice =
        action === "trash"
          ? "Moved to Trash."
          : action === "restore"
            ? "Restored."
            : "Permanently deleted.";
    } catch (cause) {
      if (active) {
        error = message(cause);
        await refreshData();
      }
    } finally {
      if (active) busy = false;
    }
  }
  return {
    get folders() {
      return active && !loadError
        ? [...folders].sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id))
        : [];
    },
    get folderFilter() {
      return folderFilter;
    },
    setFolderFilter(value: string) {
      if (!canEdit()) return;
      folderFilter = value;
      selectedId = null;
      editor = null;
    },
    createFolder(name: string) {
      return folderAction(() => vault.createFolder(name), "Folder created.");
    },
    renameFolder(id: string, name: string) {
      return folderAction(() => vault.renameFolder(id, name), "Folder renamed.");
    },
    deleteFolder(id: string) {
      return folderAction(() => vault.deleteFolder(id), "Folder deleted. Items are unfiled.");
    },
    moveItem(id: string, folderId: string | null) {
      return folderAction(() => vault.moveItems([id], folderId), "Item moved.");
    },
    get detail() {
      return detail;
    },
    get dirty() {
      return dirty;
    },
    open(id: string | null) {
      if (!canEdit()) return;
      editor = null;
      pendingSave = null;
      selectedId = id;
      error = null;
      notice = "";
    },
    get busy() {
      return busy;
    },
    get refreshing() {
      return refreshing;
    },
    get loadError() {
      if (!active) return null;
      return loadError;
    },
    get canEdit() {
      return canEdit();
    },
    get canRefresh() {
      return active && !busy && (ready || !!loadError);
    },
    get loading() {
      return active && !loadError && !ready;
    },
    get hasItems() {
      return ready && items.some((record) => !record.deletedAt);
    },
    get records() {
      return active && ready && !loadError
        ? items.filter(
            (record) =>
              !record.deletedAt &&
              (folderFilter === "all" ||
                (folderFilter === "unfiled"
                  ? record.folderId == null
                  : record.folderId === folderFilter))
          )
        : [];
    },
    get trashRecords() {
      return active && ready && !loadError ? items.filter((record) => !!record.deletedAt) : [];
    },
    get editor() {
      return editor;
    },
    get error() {
      return error;
    },
    get notice() {
      return notice;
    },
    edit,
    cancel() {
      if (!active || busy) return;
      editor = null;
      pendingSave = null;
      error = null;
      notice = "";
    },
    async save(draft: SecretDraft) {
      if (!canEdit() || !editor || draft.kind !== editor.draft.kind) return false;
      error = null;
      notice = "";
      const previous = editor.record;
      if (
        draft.kind === "login" &&
        draft.secret &&
        draft.secret !== (previous?.kind === "login" ? previous.secret : undefined) &&
        (!editor.confirmPassword || draft.secret !== editor.confirmPassword)
      ) {
        error = "Passwords do not match. Confirm the password before saving.";
        return false;
      }
      const pending = pendingSave;
      const result = constructSecret(
        previous,
        draft,
        pending?.id ?? previous?.id ?? newSecretId(),
        pending?.updatedAt ?? new SvelteDate().toISOString()
      );
      if (!result.success) {
        const fieldIssue = result.issues.find((issue) => issue.message.startsWith("Custom field "));
        if (fieldIssue) {
          error = fieldIssue.message;
          return false;
        }
        error =
          draft.kind === "sshKey" && !draft.sshKey.privateKey.trim()
            ? "Enter an SSH private key."
            : `Invalid ${secretKindLabels[draft.kind]}: A name is required; check the fields.`;
        return false;
      }
      busy = true;
      try {
        const value = result.output;
        if (pending && !sameSecret(value, pending)) {
          throw new Error("An earlier save is unconfirmed. Restore that draft to check the save.");
        }
        if (!pending) {
          if (previous) {
            vault.invalidateItemsCache();
            if (!(await refreshData()) || !active) return false;
            if (
              !sameSecret(
                items.find((record) => record.id === previous.id),
                previous
              )
            )
              throw new StaleItemMutationError();
          }
          try {
            await vault.encryptAndStore(JSON.stringify(value));
          } catch (cause) {
            if (!active) return false;
            if (!(cause instanceof CommitError)) throw cause;
          }
          if (!active) return false;
          pendingSave = value;
        }
        vault.invalidateItemsCache();
        if (!(await refreshData())) throw new UnacknowledgedStorageWriteError();
        if (!active) return false;
        const stored = items.find((record) => record.id === value.id);
        if (!sameSecret(stored, value)) throw new UnacknowledgedStorageWriteError();
        editor = null;
        pendingSave = null;
        selectedId = value.id;
        notice = "Saved.";
        return true;
      } catch (cause) {
        if (active) error = message(cause);
        return false;
      } finally {
        if (active) busy = false;
      }
    },
    async refresh() {
      if (!active || busy || (!ready && !loadError)) return;
      if (!pendingSave) editor = null;
      selectedId = null;
      busy = true;
      refreshing = true;
      error = null;
      notice = "";
      try {
        if ((await refreshData()) && active) notice = "Refreshed.";
      } finally {
        if (active) {
          busy = false;
          refreshing = false;
        }
      }
    },
    delete: (value: Secret) => changeTrash(value, "trash"),
    restore: (value: Secret) => changeTrash(value, "restore"),
    deletePermanently: (value: Secret) => changeTrash(value, "purge"),
    dispose,
  };
}

function sameSecret(left: Secret | undefined, right: Secret): boolean {
  return (
    left !== undefined &&
    JSON.stringify(v.parse(SecretSchema, left)) === JSON.stringify(v.parse(SecretSchema, right))
  );
}

function message(cause: unknown): string {
  return cause instanceof Error ? cause.message : "Local vault operation failed";
}

function newSecretId(): string {
  const random = crypto.randomUUID();
  const timestamp = Date.now().toString(16).padStart(12, "0");
  return `${timestamp.slice(0, 8)}-${timestamp.slice(8)}-7${random.slice(15)}`;
}
