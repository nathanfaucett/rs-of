import { sha256 } from "@noble/hashes/sha2.js";
import { bytesToHex, utf8ToBytes } from "@noble/hashes/utils.js";
import { isExtension } from "$lib/shared/runtime";

export type CopyResult = "failed" | "kept" | "clears";

const clearDelay = 60_000;
/** Holds a digest, because the check can run after the vault locks. */
let pending: { digest: string; timer: ReturnType<typeof setTimeout> } | undefined;

const digest = (value: string) => bytesToHex(sha256(utf8ToBytes(value)));

async function writeClipboard(value: string) {
  if (import.meta.env["TAURI_ANDROID"]) {
    const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
    await writeText(value);
  } else {
    await navigator.clipboard.writeText(value);
  }
}

/**
 * Tells if the clipboard holds the value with this digest, and clears it if `clear` then returns
 * true. It checks only where the app can do that without a prompt or a new permission.
 */
async function checkClipboard(expected: string, clear: () => boolean): Promise<boolean> {
  // An extension popup closes before the delay ends.
  if (isExtension) return false;
  if (import.meta.env["TAURI"]) {
    // Android refuses a read while another app has focus, which is where the User pastes.
    if (import.meta.env["TAURI_ANDROID"]) return false;
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<boolean>("check_clipboard", { digest: expected, clear: clear() });
  }
  const { state } = await navigator.permissions.query({
    name: "clipboard-read" as PermissionName,
  });
  if (state !== "granted") return false;
  const held = digest(await navigator.clipboard.readText()) === expected;
  if (held && clear()) await navigator.clipboard.writeText("");
  return held;
}

function cancelClear() {
  clearTimeout(pending?.timer);
  removeEventListener("focus", clearCopiedSecret);
  pending = undefined;
}

export async function copyValue(value: string, secret: boolean): Promise<CopyResult> {
  try {
    await writeClipboard(value);
  } catch {
    return "failed";
  }
  cancelClear();
  if (!secret) return "kept";
  const copied = digest(value);
  try {
    if (!(await checkClipboard(copied, () => false))) return "kept";
  } catch {
    return "kept";
  }
  cancelClear();
  pending = {
    digest: copied,
    timer: setTimeout(() => void clearCopiedSecret(), clearDelay),
  };
  return "clears";
}

/** Clears the last copied secret if the clipboard still holds it. */
export async function clearCopiedSecret(): Promise<void> {
  const current = pending;
  if (!current) return;
  clearTimeout(current.timer);
  try {
    await checkClipboard(current.digest, () => pending === current);
    if (pending === current) cancelClear();
  } catch {
    // Browsers refuse a check while the page has no focus.
    if (pending === current) addEventListener("focus", clearCopiedSecret, { once: true });
  }
}

const feedback: Record<CopyResult, string> = {
  failed: "Copy failed. Clipboard access is unavailable or denied.",
  kept: "Copied. Not cleared automatically.",
  // A browser refuses a check after the page closes or while it has no focus.
  clears: import.meta.env["TAURI"]
    ? "Copied. Clears after 60 seconds or on lock."
    : "Copied. Clears in 60 s if page is in focus.",
};

export function clipboardFeedback(result: CopyResult): string {
  return feedback[result];
}
