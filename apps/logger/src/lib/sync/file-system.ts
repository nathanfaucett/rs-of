/**
 * File System synchronization for `logger-attachments`. The open offline-first
 * File System attaches through the public SDK peer-transport seam: metadata
 * (KV snapshot protocol) and file content move over approved direct-peer
 * connections on the generic frame transport. The `logger-attachments` Storage
 * Resource is registered once in the User/Application namespace. Detach and
 * sign-out never delete local File System content.
 */

import {
  type ApplicationSdk,
  type FileSystemSyncStatus,
  fileSystemPeer,
  PeerApprovals,
  watchFileSystemSync,
} from "@ofsdk/sdk";

export type { FileSystemSyncStatus };

import { SignalingRoom } from "@ofsdk/signaling-client";
import { env } from "$env/dynamic/public";
import { openAttachmentsFileSystem } from "$lib/store/attachments";
import { loadPeerIdentity, loggerRoomId } from "./peer-identity";

export const ATTACHMENTS_FS_NAME = "logger-attachments";

const APPROVALS_STORAGE_KEY = "logger:peer-approvals:v1";
const CONFIRMED_STORAGE_KEY = "logger:fs-confirmed:v1";
const SIGNALING_STORAGE_KEY = "logger:signaling-url";

let watcher: { close(): Promise<void>; sync(): void } | undefined;
let stopRoom: (() => void) | undefined;
let fsStatus = $state<FileSystemSyncStatus>({ status: "idle" });

function signalingUrl(): string | undefined {
  const { PUBLIC_SIGNALING_URL } = env;
  return localStorage.getItem(SIGNALING_STORAGE_KEY) ?? PUBLIC_SIGNALING_URL ?? undefined;
}

function loadApprovals(): string[] {
  try {
    const parsed = JSON.parse(localStorage.getItem(APPROVALS_STORAGE_KEY) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter((key) => typeof key === "string") : [];
  } catch {
    return [];
  }
}

function loadConfirmed(): Map<string, string> {
  try {
    const parsed = JSON.parse(localStorage.getItem(CONFIRMED_STORAGE_KEY) ?? "{}");
    return new Map(
      Object.entries(parsed).filter(
        (entry): entry is [string, string] => typeof entry[1] === "string"
      )
    );
  } catch {
    return new Map();
  }
}

/** Attach the attachments File System for the signed-in User. Safe to call again; the previous attach is detached. */
export async function attachFileSystemSync(sdk: ApplicationSdk, subject: string): Promise<void> {
  await detachFileSystemSync();
  fsStatus = { status: "connecting" };
  try {
    // Register the named File System Resource once in the verified namespace.
    const storage = sdk.storage();
    const existing = (await storage.listFileSystems()).find(
      (fs) => fs.name === ATTACHMENTS_FS_NAME
    );
    if (!existing) await storage.createFileSystem(ATTACHMENTS_FS_NAME);

    const identity = await loadPeerIdentity();
    const fs = await openAttachmentsFileSystem();
    const url = signalingUrl();
    if (!url) {
      // No signaling endpoint configured: SQL sync still runs through Storage.
      fsStatus = { status: "idle" };
      return;
    }
    const roomId = await loggerRoomId(subject);
    const approvals = new PeerApprovals(identity.publicKey, loadApprovals(), (keys) => {
      localStorage.setItem(APPROVALS_STORAGE_KEY, JSON.stringify(keys));
    });
    const controller = new AbortController();
    const room = await SignalingRoom.join(
      url,
      roomId,
      { publicKey: identity.publicKey },
      controller.signal
    );
    stopRoom = () => controller.abort();
    watcher = watchFileSystemSync(fs, fileSystemPeer({ room: () => room, identity, approvals }), {
      store: roomId,
      signal: controller.signal,
      onStatus: (status) => {
        fsStatus = status;
      },
      loadConfirmed,
      persistConfirmed: (confirmed) => {
        localStorage.setItem(CONFIRMED_STORAGE_KEY, JSON.stringify(Object.fromEntries(confirmed)));
      },
    });
  } catch (cause) {
    fsStatus = {
      status: "error",
      error: cause instanceof Error ? cause : new Error("File System attach failed", { cause }),
    };
  }
}

/** Detach File System synchronization. Local content is never deleted. */
export async function detachFileSystemSync(): Promise<void> {
  stopRoom?.();
  stopRoom = undefined;
  const current = watcher;
  watcher = undefined;
  if (current) await current.close();
  fsStatus = { status: "idle" };
}

/** Wake the File System sync round after local attachment writes or deletes. */
export function notifyFileSystemChanged(): void {
  watcher?.sync();
}

export function fileSystemSyncStatus(): FileSystemSyncStatus {
  return fsStatus;
}
