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
  roomSelected: string;
  roomEmpty: string;
  roomWarning: string;
  allowHeading: string;
  allowButton: string;
  allowText: string;
  directBound: string;
  serverUnavailable: string;
  prerequisites: string;
  syncHint: string;
  syncButton: string;
  syncStatus: Record<DeviceSyncStatus, string>;
}

export const defaultDeviceSettingsCopy: DeviceSettingsCopy = {
  intro:
    "Direct sync does not need a server account. Use the same web address and trusted signaling URL on both devices. Ask whoever runs your signaling service for its URL.",
  roomSelected: "A Room is selected.",
  roomEmpty: "No Room selected.",
  roomWarning: "This phrase is not a password for your local data.",
  allowHeading: "Allow direct sync",
  allowButton: "Allow direct sync",
  allowText:
    "Allow sync on both devices. This allows approved devices to exchange application data in this browser profile, even while locked. You cannot change the bound Room or switch to server sync in this profile.",
  directBound: "Direct sync is bound to this Room.",
  serverUnavailable:
    "Direct sync is unavailable with signed-in server sync. To switch modes, restore or import your data in a new browser profile.",
  prerequisites: "Save a signaling URL and select a Room first.",
  syncHint:
    "For direct sync, keep this app open on the other device and select Sync now. To restore to a clean profile, sync before you create data.",
  syncButton: "Sync now",
  syncStatus: {
    idle: "Ready for a sync request",
    connecting: "Connecting to device…",
    syncing: "Synchronizing application data…",
    synced: "Direct sync complete",
    error: "Direct sync did not complete. Try again. Local data is still available.",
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
  requesting: boolean;
  unifiedOrigin?: string;
  copy?: DeviceSettingsCopy;
  saveSettings(settings: PeerStoreSettings): Promise<void>;
  allowSync(roomId: string): Promise<void>;
  syncNow(publicKey: string): void | Promise<void>;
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
