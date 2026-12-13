import type { DirectSyncSession, PeerStoreSettings } from "@ofsdk/sdk";

export type DeviceSyncMode =
  | Readonly<{ kind: "storage" }>
  | Readonly<{ kind: "direct"; roomId: string }>;

export type DeviceSyncStatus = "idle" | "connecting" | "syncing" | "synced" | "error";

/** One approved device in the list, with its unverified discovery hints. */
export type DevicePeer = Readonly<{
  publicKey: string;
  presence: "recent" | "absent" | "unknown";
  /** Live direct-session connection state, when a session runs. */
  attempt?: "opening" | "listening" | "live";
}>;

export interface DeviceSettingsCopy {
  intro: string;
  /** Private Room card. */
  roomHeading: string;
  roomNone: string;
  roomActive: string;
  roomPrivate: string;
  roomKept: string;
  roomSelected: string;
  roomLabel: string;
  roomCreateButton: string;
  roomJoinButton: string;
  roomCopyButton: string;
  roomCopied: string;
  roomWarning: string;
  /** Direct sync consent card. */
  allowHeading: string;
  allowButton: string;
  allowText: string;
  directBound: string;
  serverUnavailable: string;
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
  syncStatus: Record<DeviceSyncStatus, string>;
}

export const defaultDeviceSettingsCopy: DeviceSettingsCopy = {
  intro:
    "Direct sync needs no account and no server sign-in. Two devices exchange data automatically when both are online in the same private Room. Set the same trusted signaling URL on both devices, then give them the same Room.",
  roomHeading: "Private Room",
  roomNone: "No private Room on this device yet.",
  roomActive: "This device is in a private Room.",
  roomPrivate:
    "A Room is one 12-word phrase. Create it here and enter the same phrase on your other device. The phrase never leaves this device. Only the Room ID reaches the signaling service.",
  roomKept:
    "Keep this phrase. This device stores only the Room ID and cannot show the phrase again. You need the phrase to add another device.",
  roomSelected: "Private Room set on this device.",
  roomLabel: "Room",
  roomCreateButton: "Create private Room",
  roomJoinButton: "Use this Room",
  roomCopyButton: "Copy phrase",
  roomCopied: "Phrase copied.",
  roomWarning: "This phrase protects your Room. It is not a password for your local data.",
  allowHeading: "Direct sync on this device",
  allowButton: "Allow direct sync",
  allowText:
    "Allow direct sync to exchange application data with the other approved devices in this Room. This applies to all local data in this browser profile, even while locked. You cannot change the bound Room or switch to server sync in this profile.",
  directBound: "Direct sync is bound to this Room.",
  serverUnavailable:
    "Direct sync is unavailable with signed-in server sync. To switch, restore or import your data in a new browser profile.",
  prerequisites: "Save a signaling URL and select a private Room first.",
  addHeading: "Add a device",
  addText:
    "Create an invitation on this device, then scan the QR code or open the link on the other device. Only this device approves the new device. Compare fingerprints before you confirm.",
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
  syncStatus: {
    idle: "Waiting to connect with your devices",
    connecting: "Connecting to your Room…",
    syncing: "Synchronizing…",
    synced: "Data is synchronized",
    error: "Sync needs attention. Local data is still available.",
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
  extraStatus?: Readonly<{ text: string }>;
  unifiedOrigin?: string;
  copy?: DeviceSettingsCopy;
  saveSettings(settings: PeerStoreSettings): Promise<void>;
  allowSync(roomId: string): Promise<void>;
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
