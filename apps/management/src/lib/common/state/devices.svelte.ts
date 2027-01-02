import type { Device, DeviceInvitation, DeviceList, SyncRule } from "@ofsdk/device-client";
import { deviceApi } from "./deviceClient.svelte";
import { managementPolicyError, managementPolicyStatus } from "./managementPolicyError";

export type { Device, DeviceInvitation, DeviceList, SyncRule };

export function listDevices(): Promise<DeviceList> {
  return deviceApi.listDevices();
}

export function inviteDevice() {
  return deviceApi.inviteDevice();
}

export function confirmDevice(id: string, publicKey: string, rule: SyncRule): Promise<void> {
  return deviceApi.confirmDevice({ id, confirmDeviceRequest: { publicKey, rule } });
}

export function renameDevice(id: string, name: string): Promise<void> {
  return deviceApi.renameDevice({ id, renameDeviceRequest: { name } });
}

export function setDeviceRule(id: string, syncRule: SyncRule): Promise<void> {
  return deviceApi.setDeviceRule({ id, syncRule });
}

/** Removes a Node, or withdraws an open invitation. */
export function removeDevice(id: string): Promise<void> {
  return deviceApi.removeDevice({ id });
}

export function isLimited(rule: SyncRule): boolean {
  return rule.applications.length > 0 || rule.users.length > 0;
}

/** Shows the reason that the Device service gives, because its conflicts have different causes. */
export async function deviceError(cause: unknown, action: string): Promise<string> {
  if (managementPolicyStatus(cause) === 409) {
    const body = await (cause as { response: Response }).response
      .clone()
      .json()
      .catch(() => undefined);
    if (typeof body?.error_description === "string") return body.error_description;
  }
  return managementPolicyError(cause, action);
}
