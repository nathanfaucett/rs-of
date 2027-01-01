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

  it("shows work on either path", () => {
    expect(syncSummary(on("syncing"), on("synced")).text).toBe("Syncing");
    expect(syncSummary(on("synced"), on("connecting")).text).toBe("Connecting");
  });

  it("does not show Synced until each path in use finished", () => {
    expect(syncSummary(on("idle"), on("synced")).text).toBe("Not connected");
    expect(syncSummary(on("synced"), on("idle")).text).toBe("Not connected");
    expect(syncSummary(off, on("synced")).text).toBe("Synced");
    expect(syncSummary(on("synced"), on("synced")).text).toBe("Synced");
  });
});
