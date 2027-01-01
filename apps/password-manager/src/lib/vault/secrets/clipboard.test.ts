import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { clearCopiedSecret, copyValue } from "./clipboard";

const unfocused = () => new DOMException("Document is not focused.", "NotAllowedError");
let text = "";
let focused = true;
let permission: PermissionState = "granted";

beforeEach(() => {
  vi.useFakeTimers();
  text = "";
  focused = true;
  permission = "granted";
  vi.spyOn(navigator.permissions, "query").mockImplementation(
    async () => ({ state: permission }) as PermissionStatus
  );
  vi.spyOn(navigator.clipboard, "readText").mockImplementation(async () => {
    if (!focused) throw unfocused();
    return text;
  });
  vi.spyOn(navigator.clipboard, "writeText").mockImplementation(async (value) => {
    if (!focused) throw unfocused();
    text = value;
  });
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function focus() {
  focused = true;
  window.dispatchEvent(new Event("focus"));
}

it("clears a copied secret when the User returns after 60 seconds in another window", async () => {
  expect(await copyValue("secret", true)).toBe("clears");
  focused = false;
  await vi.advanceTimersByTimeAsync(60_000);
  expect(text).toBe("secret");
  focus();
  await vi.waitFor(() => expect(text).toBe(""));
});

it("keeps text that the User copied elsewhere before the return", async () => {
  await copyValue("secret", true);
  focused = false;
  await clearCopiedSecret();
  text = "other";
  focus();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(text).toBe("other");
});

it("gives a new copy its own 60 seconds after a check that could not run", async () => {
  await copyValue("first", true);
  focused = false;
  await clearCopiedSecret();
  focused = true;
  await copyValue("second", true);
  focus();
  await vi.advanceTimersByTimeAsync(59_000);
  expect(text).toBe("second");
  await vi.advanceTimersByTimeAsync(1_000);
  expect(text).toBe("");
});

it("leaves the clipboard unchanged when the permission is removed before the check", async () => {
  await copyValue("secret", true);
  permission = "prompt";
  await vi.advanceTimersByTimeAsync(60_000);
  expect(text).toBe("secret");
  expect(navigator.clipboard.readText).toHaveBeenCalledTimes(1);
});

it("does not promise to clear a value that it cannot check", async () => {
  vi.mocked(navigator.permissions.query).mockRejectedValue(new TypeError("Unsupported name"));
  expect(await copyValue("secret", true)).toBe("kept");
  expect(navigator.clipboard.readText).not.toHaveBeenCalled();
});
