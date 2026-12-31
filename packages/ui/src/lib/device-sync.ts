import type { AppJson, DeviceSync, DeviceSyncStatus } from "@ofsdk/sdk";
import type { NotificationTone } from "./Notification.svelte";
import type { SyncChannelStatus } from "./SyncStatus.svelte";

/** The device channel for `SyncStatus`, from the status of the SDK. */
export function deviceChannelStatus(status: DeviceSyncStatus | undefined): SyncChannelStatus {
  const state = status?.state ?? "off";
  return state === "off" || state === "loading" ? "idle" : state;
}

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

export interface DeviceSettingsProps {
  /** The app's device sync. It owns the Room, approvals, and connections. */
  sync: DeviceSync;
  settingsPath: string;
  /** What a Room does with this app's data, in the app's words. */
  serverSyncNotice?: string;
  /** Passed to the app's `bind` hook for a new Room, such as the data shown to the User. */
  details?: AppJson;
  /** Reports a temporary message through the app's top-level popup system. */
  notify: (message: string, tone: NotificationTone) => void;
}

/**
 * The signaling server of a configured Unified Node, as a base URL. Without a
 * configured Node, the result is empty and the app default applies.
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
