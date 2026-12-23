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

export function suggestedDeviceName(userAgent: string, maxTouchPoints: number): string {
  if (/iPhone|iPod/i.test(userAgent)) return "iPhone";
  if (/iPad/i.test(userAgent) || (/Macintosh/i.test(userAgent) && maxTouchPoints > 1)) {
    return "iPad";
  }
  if (/Android/i.test(userAgent))
    return /Mobile/i.test(userAgent) ? "Android phone" : "Android tablet";
  if (/Windows Phone/i.test(userAgent)) return "Windows phone";
  if (/Windows/i.test(userAgent)) return "Windows desktop";
  if (/CrOS/i.test(userAgent)) return "Chromebook";
  if (/Macintosh/i.test(userAgent)) return "Mac";
  if (/Linux/i.test(userAgent)) return /Mobile/i.test(userAgent) ? "Linux phone" : "Linux desktop";
  return /Mobile/i.test(userAgent) ? "Phone" : "Browser device";
}

export const deviceSettingsCopy = {
  intro: "Sync automatically when both devices have the app open. No sign-in needed.",
  roomNewText:
    "Create a new Room for your devices, or join a Room with the 12-word code from one of your devices.",
  roomSwitchText: "Data you bind to this Room will stop syncing with the server.",
  createButton: "Create a new room",
  newChainButton: "Start a new sync chain",
  newChainText:
    "Sync moves to a new Room. Devices in the old Room stop syncing with this profile. No data is erased.",
  newChainConfirm: "Start the new sync chain",
  resetChainButton: "Turn off device sync",
  resetChainText:
    "This removes the Room binding from this browser profile. You can create a Room or join one with a sync code again. Data on every device, including this one, stays as it is.",
  resetChainConfirm: "Turn off device sync",
  joinButton: "I have a sync code",
  joinLabel: "Sync code",
  joinSubmit: "Join this room",
  allowButton: "Allow direct sync",
  allowText:
    "Finish binding this data to the Room. Approved devices can sync even when the app is locked.",

  codeCopyButton: "Copy code",
  codeCopied: "Code copied.",
  codeKeepText: "Use this code to join the Room on another device.",
  codeWarning: "Keep it private. It is not your data password.",
  prerequisites:
    "No connection server is set. Enter the address from your provider, or scan an invite from your other device.",

  manualHeading: "Manual device approval",
  manualText: "Manual approval applies to this device only. Approve the other device separately.",
  manualKeyLabel: "This device’s public key",
  manualPasteLabel: "Paste public key",
  inviteButton: "Add a device",
  scanButton: "Scan invitation",
  cancelButton: "Cancel pairing",
  listHeading: "Your other devices",

  removeText:
    "Removing a device stops exchange with it. It does not erase copies already on that device.",
  removeButton: "Remove device",
  retryRemoval: "Retry removal",
  blockedRemoval: "Device is blocked here. Retry removal to save it.",
  signalingLabel: "Signaling URL",
  signalingText:
    "Your devices meet here. Enter the signaling service base URL, including its mount path if it has one. Use wss://node.example.com/signaling for Unified or wss://signal.example.com for standalone. The URL and credentials are saved in this browser profile.",
  signalingUsernameLabel: "Username (optional)",
  signalingPasswordLabel: "Password (optional)",
  saveSignalingButton: "Save signaling URL",
  signalingUnreachable:
    "The signaling server did not answer. Rooms meet there, so check the URL and the server, then retry.",
  syncStatus: {
    idle: "Waiting for your other devices",
    connecting: "Connecting to your Room…",
    signaling:
      "The signaling server is not reachable. Rooms need it, so device sync waits for it. Local data is still available.",
    syncing: "Synchronizing…",
    synced: "Direct sync complete",
    error: "Direct sync needs attention. Local data is still available.",
  },
};

export interface DeviceSettingsProps<Mode extends DeviceSyncMode> {
  settingsPath: string;
  mode?: Mode;
  authenticated: boolean;
  directStatus: DeviceSyncStatus;
  /** Live direct session, when one runs. Supplies Room presence for each device. */
  directSession?: DirectSyncSession;
  unifiedOrigin?: string;

  saveSettings(settings: PeerStoreSettings): Promise<void>;
  allowSync(roomId: string, code: string, createdHere?: true): Promise<void>;
  /** Durable code, when the application retains it with the binding. */
  roomCode?: string;
  /** Starts a new sync chain from the binding shown at confirmation. */
  startNewChain(expected: Mode | undefined): Promise<string | undefined>;
  /** Removes the Room binding, when the application can claim a Room again. */
  resetSyncChain?: (expected: Mode | undefined) => Promise<void>;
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
  url.pathname = "/signaling";
  url.search = "";
  url.hash = "";
  return url.href;
}

/** The parts of a stored signaling URL shown as separate input fields. */
export type SignalingUrlParts = {
  /** Base URL without credentials, e.g. `wss://signal.example.com`. */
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

/** Separates credentials for the form. Invalid paths stay visible for correction. */
export function splitSignalingUrl(value: string): SignalingUrlParts {
  const fresh = { base: value, username: "", password: "" };
  try {
    const url = new URL(value.trim());
    const username = decode(url.username);
    const password = decode(url.password);
    url.username = "";
    url.password = "";
    const base = url.href === `${url.origin}/` ? url.origin : url.href;
    return { base, username, password };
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
  const problem =
    "Enter a secure signaling URL, such as wss://signal.example.com or wss://node.example.com/signaling.";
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
  const path = url.pathname.replace(/\/+$/, "");
  if (path.endsWith("/v1/ws")) throw new Error(problem);
  if (url.search || url.hash) throw new Error(problem);
  if (url.username || url.password) {
    throw new Error("Enter credentials in the username and password fields, not in the URL.");
  }
  const name = username.trim();
  if ((name === "") !== (password === "")) {
    throw new Error("Enter both a username and a password, or neither.");
  }
  const auth = name ? `${encodeURIComponent(name)}:${encodeURIComponent(password)}@` : "";
  return `${url.protocol}//${auth}${url.host}${path}`;
}
