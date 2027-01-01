import { describe, expect, it } from "vitest";
import { syncSummary } from "./sync-summary";

const off = { status: "idle", active: false } as const;
const on = (status: Parameters<typeof syncSummary>[0]["status"]) => ({ status, active: true });

describe("syncSummary", () => {
  it.each(["error", "signaling", "blocked"] as const)(
    "shows a device sync problem (%s) while server sync works",
    (problem) => {
      expect(syncSummary(on(problem), on("synced")).text).toBe("Needs attention");
      expect(syncSummary(on(problem), on("syncing")).text).toBe("Needs attention");
    }
  );

  it("shows a server sync problem while device sync works", () => {
    expect(syncSummary(on("synced"), on("error")).text).toBe("Needs attention");
  });

  it("shows a problem on a path that the open data does not use", () => {
    expect(syncSummary(off, { status: "error", active: false }).text).toBe("Needs attention");
  });

  it("names data without a sync path as local", () => {
    expect(syncSummary(off, off).text).toBe("Only on this device");
    expect(syncSummary(off, { status: "synced", active: false }).text).toBe("Only on this device");
  });

  it("does not guess before the sync paths are known", () => {
    expect(syncSummary(off, off, true).text).toBe("Checking sync");
    expect(syncSummary(off, { status: "error", active: false }, true).text).toBe("Needs attention");
  });

  it("shows work on either path", () => {
    expect(syncSummary(on("syncing"), on("synced")).text).toBe("Syncing");
    expect(syncSummary(on("synced"), on("connecting")).text).toBe("Connecting");
  });

  it("shows Synced with the server while approved devices are away", () => {
    expect(syncSummary(on("idle"), on("synced")).text).toBe("Synced");
    expect(syncSummary(off, on("synced")).text).toBe("Synced");
    expect(syncSummary(on("synced"), on("synced")).text).toBe("Synced");
  });

  it("does not hide a server that is not connected", () => {
    expect(syncSummary(on("synced"), on("idle")).text).toBe("Not connected");
    expect(syncSummary(off, on("idle")).text).toBe("Not connected");
  });

  it("follows device sync without a server", () => {
    expect(syncSummary(on("synced"), off).text).toBe("Synced");
    expect(syncSummary(on("idle"), off).text).toBe("Not connected");
  });
});
