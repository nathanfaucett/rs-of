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

/** The clipboard, only where the app can read it without a prompt or a new permission. */
async function readableClipboard(): Promise<Pick<Clipboard, "readText" | "writeText"> | undefined> {
  // An extension popup closes before the delay ends.
  if (isExtension) return undefined;
  if (import.meta.env["TAURI"]) {
    // Android refuses a read while another app has focus, which is where the User pastes.
    return import.meta.env["TAURI_ANDROID"]
      ? undefined
      : await import("@tauri-apps/plugin-clipboard-manager");
  }
  const { state } = await navigator.permissions.query({
    name: "clipboard-read" as PermissionName,
  });
  return state === "granted" ? navigator.clipboard : undefined;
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
  try {
    const clipboard = await readableClipboard();
    if ((await clipboard?.readText()) !== value) return "kept";
  } catch {
    return "kept";
  }
  cancelClear();
  pending = {
    digest: digest(value),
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
    const clipboard = await readableClipboard();
    const held = clipboard && digest(await clipboard.readText()) === current.digest;
    if (pending !== current) return;
    if (held) await clipboard.writeText("");
    if (pending === current) cancelClear();
  } catch {
    // Browsers refuse a check while the page has no focus.
    if (pending === current) addEventListener("focus", clearCopiedSecret, { once: true });
  }
}

const feedback: Record<CopyResult, string> = {
  failed: "Copy failed. Clipboard access is unavailable or denied.",
  kept: "Copied. Not cleared automatically.",
  clears: "Copied. Clears after 60 seconds or on lock.",
};

export function clipboardFeedback(result: CopyResult): string {
  return feedback[result];
}
