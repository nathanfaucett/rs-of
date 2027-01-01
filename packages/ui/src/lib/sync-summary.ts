import type { SyncChannelStatus } from "./SyncStatus.svelte";

export interface SyncChannel {
  status: SyncChannelStatus;
  /** Whether this channel syncs the data that the User sees. */
  active: boolean;
}

export type SyncSummary = Readonly<{
  state: "local" | "problem" | "busy" | "synced" | "waiting";
  text: string;
}>;

export function isSyncProblem(status: SyncChannelStatus): boolean {
  return status === "error" || status === "signaling" || status === "blocked";
}

/**
 * One status for both channels. A problem on either channel is always shown. `checking` is true
 * until the app knows which channels are active.
 */
export function syncSummary(
  direct: SyncChannel,
  cloud: SyncChannel,
  checking = false
): SyncSummary {
  if (isSyncProblem(direct.status) || isSyncProblem(cloud.status)) {
    return { state: "problem", text: "Needs attention" };
  }
  if (checking) return { state: "busy", text: "Checking sync" };
  const used = [direct, cloud].filter(({ active }) => active).map(({ status }) => status);
  if (used.length === 0) return { state: "local", text: "Only on this device" };
  if (used.includes("syncing")) return { state: "busy", text: "Syncing" };
  if (used.includes("connecting")) return { state: "busy", text: "Connecting" };
  // Devices are often away, so a completed server sync does not wait for them.
  if ((cloud.active ? cloud : direct).status === "synced") {
    return { state: "synced", text: "Synced" };
  }
  return { state: "waiting", text: "Not connected" };
}
