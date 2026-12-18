import type { DirectSyncSession, PeerStoreSettings } from "@ofsdk/sdk";
import type { NotificationTone } from "./Notification.svelte";

/** The Room this browser profile's data synchronizes in. */
export type DeviceSyncMode = Readonly<{ kind: "direct"; roomId: string }>;

export type DeviceSyncStatus = "idle" | "connecting" | "syncing" | "synced" | "error" | "signaling";

/** One approved device in the list, with its unverified discovery hints. */
export type DevicePeer = Readonly<{
  publicKey: string;
  presence: "recent" | "absent" | "unknown";
  /** Live direct-session connection state, when a session runs. */
  attempt?: "opening" | "listening" | "live";
}>;

export interface DeviceSettingsCopy {
  intro: string;
  /** The Room identity: its name, create or join one with a sync code, or start a new chain. */
  roomHeading: string;
  roomNewText: string;
  roomSwitchText: string;
  createButton: string;
  newChainButton: string;
  newChainText: string;
  newChainConfirm: string;
  /** Removes the Room binding so this profile can claim a Room again. */
  resetChainButton: string;
  resetChainText: string;
  resetChainConfirm: string;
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
  signalingUsernameLabel: string;
  signalingPasswordLabel: string;
  saveSignalingButton: string;
  /** Shown when the signaling server does not answer a Room join check. */
  signalingUnreachable: string;
  /** One text per direct-sync status shown on the bound Room card. */
  syncStatus: Record<DeviceSyncStatus, string>;
}

/** One copy for every app. Direct device sync has one UX, so the words never differ per app. */
export const deviceSettingsCopy: DeviceSettingsCopy = {
  intro:
    "Sync your own devices in one private Room. No account and no server sign-in are needed. Direct sync starts on its own when both devices are online in the same Room.",
  roomHeading: "Your room",
  roomNewText:
    "Create a new Room for your devices, or join a Room with the 12-word code from one of your devices.",
  roomSwitchText:
    "This browser profile uses server sync. Choosing a Room moves this profile's data sync to that Room and stops server sync in this profile.",
  createButton: "Create a new room",
  newChainButton: "Start a new sync chain",
  newChainText:
    "Starting a new sync chain leaves this Room and its approved devices. The next Room starts empty, and this profile's data sync moves to it.",
  newChainConfirm: "Start the new sync chain",
  resetChainButton: "Reset sync chain",
  resetChainText:
    "This removes the Room binding from this browser profile. You can create a Room or join one with a sync code again. Data on every device, including this one, stays as it is.",
  resetChainConfirm: "Remove the Room binding",
  joinButton: "I have a sync code",
  joinLabel: "Sync code",
  joinSubmit: "Join this room",
  allowButton: "Allow direct sync",
  allowText:
    "Allow direct sync to exchange this profile's synced data with the other approved devices in this Room. Direct sync keeps working while this app is locked. Choosing a Room is durable; to use a different Room, start a new sync chain.",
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
    "Your devices meet here. Enter the server's base URL, without any path, for example wss://signal.example.com. The URL and credentials are only saved in this browser profile.",
  signalingUsernameLabel: "Username (optional)",
  signalingPasswordLabel: "Password (optional)",
  saveSignalingButton: "Save signaling URL",
  signalingUnreachable:
    "The signaling server did not answer. Rooms meet there, so check the URL and the server, then retry.",
  syncStatus: {
    idle: "Ready to exchange with your devices",
    connecting: "Connecting to your Room…",
    signaling:
      "The signaling server is not reachable. Rooms need it, so device sync waits for it. Local data is still available.",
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
  unifiedOrigin?: string;
  copy?: DeviceSettingsCopy;
  saveSettings(settings: PeerStoreSettings): Promise<void>;
  allowSync(roomId: string, code: string, createdHere?: true): Promise<void>;
  /** Durable code, when the application retains it with the binding. */
  roomCode?: string;
  /** Starts a new sync chain from the binding shown at confirmation. */
  startNewChain(expected: DeviceSyncMode | undefined): Promise<string | undefined>;
  /** Removes the Room binding, when the application can claim a Room again. */
  resetSyncChain?: (expected: DeviceSyncMode | undefined) => Promise<void>;
  /** Reports a temporary message through the app's top-level popup system. */
  notify: (message: string, tone: NotificationTone) => void;
}

/**
 * Suggested signaling server for a configured Unified Node origin, as a base
 * URL. A build with no configured origin suggests no local address; the person
 * enters the URL of their own signaling server.
 */
export function unifiedSignalingUrl(origin?: string): string {
  if (!origin) return "";
  const url = new URL(origin);
  url.protocol = url.protocol === "http:" ? "ws:" : "wss:";
  url.username = "";
  url.password = "";
  url.pathname = "/";
  url.search = "";
  url.hash = "";
  return url.origin;
}

/** The parts of a stored signaling URL shown as separate input fields. */
export type SignalingUrlParts = {
  /** Base URL without credentials or a path, e.g. `wss://signal.example.com`. */
  base: string;
  username: string;
  password: string;
};

function decode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

/**
 * Split a stored signaling URL for display. Tolerates the legacy full endpoint
 * (`/v1/ws`, `/signaling/v1/ws`) so an upgrade can rewrite it. Anything
 * unparseable comes back untouched for the user to fix.
 */
export function splitSignalingUrl(value: string): SignalingUrlParts {
  const fresh = { base: value, username: "", password: "" };
  try {
    const url = new URL(value.trim());
    const path = url.pathname.replace(/\/+$/, "");
    if (url.search || url.hash) return fresh;
    if (path !== "" && path !== "/v1/ws" && path !== "/signaling/v1/ws") return fresh;
    return {
      base: `${url.protocol}//${url.host}`,
      username: decode(url.username),
      password: decode(url.password),
    };
  } catch {
    return fresh;
  }
}

/**
 * Validate the signaling fields and compose the URL to store. Throws with a
 * user-facing message. The client appends the WebSocket path itself.
 */
export function composeSignalingUrl(base: string, username: string, password: string): string {
  const value = base.trim();
  const problem = "Enter a secure signaling URL without a path, such as wss://signal.example.com.";
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    throw new Error(problem);
  }
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if (!(url.protocol === "wss:" || (url.protocol === "ws:" && loopback))) {
    throw new Error(problem);
  }
  if (url.pathname !== "" && url.pathname !== "/") throw new Error(problem);
  if (url.search || url.hash) throw new Error(problem);
  if (url.username || url.password) {
    throw new Error("Enter credentials in the username and password fields, not in the URL.");
  }
  const name = username.trim();
  if ((name === "") !== (password === "")) {
    throw new Error("Enter both a username and a password, or neither.");
  }
  const auth = name ? `${encodeURIComponent(name)}:${encodeURIComponent(password)}@` : "";
  return `${url.protocol}//${auth}${url.host}`;
}
