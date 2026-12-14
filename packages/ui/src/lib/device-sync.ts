import type { DirectSyncSession, PeerStoreSettings } from "@ofsdk/sdk";
import type { NotificationTone } from "./Notification.svelte";

/** The Room this browser profile's data synchronizes in. */
export type DeviceSyncMode = Readonly<{ kind: "direct"; roomId: string }>;

export type DeviceSyncStatus = "idle" | "connecting" | "syncing" | "synced" | "error";

/** One approved device in the list, with its unverified discovery hints. */
export type DevicePeer = Readonly<{
  publicKey: string;
  presence: "recent" | "absent" | "unknown";
  /** Live direct-session connection state, when a session runs. */
  attempt?: "opening" | "listening" | "live";
}>;

/** One resource status: an icon state and its short title. */
export type DeviceResourceStatus = Readonly<{
  status: DeviceSyncStatus;
  text: string;
}>;

export interface DeviceSettingsCopy {
  intro: string;
  /** The Room identity: its name, create or join one with a sync code, or start a new chain. */
  roomHeading: string;
  roomNameLabel: string;
  roomNamePlaceholder: string;
  roomNameSave: string;
  roomNameSaved: string;
  roomNewText: string;
  roomSwitchText: string;
  createButton: string;
  newChainButton: string;
  newChainText: string;
  newChainConfirm: string;
  joinButton: string;
  joinLabel: string;
  joinSubmit: string;
  /** Direct sync consent and status. */
  allowButton: string;
  allowText: string;
  directBound: string;
  /** The sync code card. */
  codeText: string;
  codeCopyButton: string;
  codeCopied: string;
  codeKeepText: string;
  codeWarning: string;
  prerequisites: string;
  /** Pairing card. */
  addHeading: string;
  addText: string;
  manualHeading: string;
  manualText: string;
  manualKeyLabel: string;
  manualPasteLabel: string;
  inviteButton: string;
  scanButton: string;
  cancelButton: string;
  /** Approved device list. */
  listHeading: string;
  listAutoText: string;
  removeText: string;
  removeButton: string;
  retryRemoval: string;
  blockedRemoval: string;
  /** Signaling card. Direct device sync does not work without it. */
  signalingLabel: string;
  signalingText: string;
  saveSignalingButton: string;
  syncStatus: Record<DeviceSyncStatus, string>;
}

/** One copy for every app. Direct device sync has one UX, so the words never differ per app. */
export const deviceSettingsCopy: DeviceSettingsCopy = {
  intro:
    "Sync your own devices in one private Room. No account and no server sign-in are needed. Direct sync starts on its own when both devices are online in the same Room.",
  roomHeading: "Your room",
  roomNameLabel: "Room name",
  roomNamePlaceholder: "Name this Room, for example Home",
  roomNameSave: "Save Room name",
  roomNameSaved: "Room name saved",
  roomNewText:
    "Create a new Room for your devices, or join a Room with the 12-word code from one of your devices.",
  roomSwitchText:
    "This browser profile uses server sync. Choosing a Room moves this profile's data sync to that Room and stops server sync in this profile.",
  createButton: "Create a new room",
  newChainButton: "Start a new sync chain",
  newChainText:
    "Starting a new sync chain leaves this Room and its approved devices. The next Room starts empty, and this profile's data sync moves to it.",
  newChainConfirm: "Start the new sync chain",
  joinButton: "I have a sync code",
  joinLabel: "Sync code",
  joinSubmit: "Join this room",
  allowButton: "Allow direct sync",
  allowText:
    "Allow direct sync to exchange this profile's data with the other approved devices in this Room. This applies to all local data in this browser profile, even while locked. Choosing a Room is durable; to use a different Room, start a new sync chain.",
  directBound: "Direct sync is bound to this Room.",
  codeText:
    "Enter these words on your other device, or scan its invitation. Keep the code private. It stays on your devices; only the Room ID reaches the signaling service.",
  codeCopyButton: "Copy code",
  codeCopied: "Code copied.",
  codeKeepText:
    "Copy this code and keep it. You need the same words to add another device, or to restore this one.",
  codeWarning: "This code protects your sync Room. It is not a password for your local data.",
  prerequisites: "Save a signaling URL first.",
  addHeading: "Add a device",
  addText:
    "Create an invitation on this device, then scan the QR code or open the link on the other device. Only this device approves the new device. Invitations expire after five minutes.",
  manualHeading: "Add a device with its key",
  manualText: "Manual approval applies to this device only. Approve the other device separately.",
  manualKeyLabel: "This device’s public key",
  manualPasteLabel: "Paste public key",
  inviteButton: "Create invitation",
  scanButton: "Scan invitation",
  cancelButton: "Cancel pairing",
  listHeading: "Approved devices",
  listAutoText:
    "Approved devices exchange data on their own. Open this app on the other device; both must be online in the same Room.",
  removeText:
    "Removing a device stops exchange with it. It does not erase copies already on that device.",
  removeButton: "Remove device",
  retryRemoval: "Retry removal",
  blockedRemoval: "Device is blocked here. Retry removal to save it.",
  signalingLabel: "Signaling URL",
  signalingText:
    "Your devices meet here. Save this address first: without it, no Room, code, or device works.",
  saveSignalingButton: "Save signaling URL",
  syncStatus: {
    idle: "Ready to exchange with your devices",
    connecting: "Connecting to your Room…",
    syncing: "Synchronizing…",
    synced: "Direct sync complete",
    error: "Direct sync needs attention. Local data is still available.",
  },
};

export interface DeviceSettingsProps {
  settingsPath: string;
  mode?: DeviceSyncMode;
  authenticated: boolean;
  directStatus: DeviceSyncStatus;
  /** Live direct session, when one runs. Supplies Room presence for each device. */
  directSession?: DirectSyncSession;
  /** Optional second resource status, reported beside the record status. */
  extraStatus?: DeviceResourceStatus;
  unifiedOrigin?: string;
  copy?: DeviceSettingsCopy;
  saveSettings(settings: PeerStoreSettings): Promise<void>;
  allowSync(roomId: string): Promise<void>;
  /** Leaves the bound Room and starts a new sync chain, and returns its 12-word code. */
  startNewChain(): Promise<string>;
  /** Reports a temporary message through the app's top-level popup system. */
  notify?: (message: string, tone: NotificationTone) => void;
}

/** Default signaling endpoint for a Unified Node origin. */
export function unifiedSignalingUrl(origin?: string): string {
  const url = new URL(origin ?? "https://unified.localhost:1355");
  url.protocol = url.protocol === "http:" ? "ws:" : "wss:";
  url.pathname = "/signaling/v1/ws";
  url.search = "";
  url.hash = "";
  return url.href;
}
