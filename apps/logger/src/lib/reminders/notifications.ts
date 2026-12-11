/**
 * Browser Notification adapter. Permission and delivery are origin-local:
 * they never synchronize. Delivery is best-effort while Logger is running.
 */

export type NotificationPermissionState = "unsupported" | "default" | "granted" | "denied";

export function notificationSupported(): boolean {
  return typeof Notification !== "undefined";
}

export function permissionState(): NotificationPermissionState {
  if (!notificationSupported()) return "unsupported";
  return Notification.permission as NotificationPermissionState;
}

/** Must only be called from an explicit user action. */
export async function requestPermission(): Promise<NotificationPermissionState> {
  if (!notificationSupported()) return "unsupported";
  const result = await Notification.requestPermission();
  return result as NotificationPermissionState;
}

export function deliver(title: string, body: string): void {
  if (!notificationSupported() || Notification.permission !== "granted") return;
  try {
    new Notification(title, { body });
  } catch {
    // Best effort: throttling or unsupported presentation must not break logging.
  }
}
