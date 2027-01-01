import { onMount, untrack } from "svelte";
import type { createNotifications, DefaultNotificationType } from "./notifications.svelte";
import { prepareOffline } from "./offline";
import { isOnline } from "./online.svelte";

interface OfflineNoticeOptions {
  base: string;
  storage: string;
  update: string;
  /** Local storage key that records the readiness notice for this browser profile. */
  readyKey: string;
  checkWorker?: boolean;
  notifications: ReturnType<typeof createNotifications<DefaultNotificationType>>;
}

export function useOfflineNotices({
  base,
  storage,
  update,
  readyKey,
  checkWorker = true,
  notifications,
}: OfflineNoticeOptions) {
  onMount(() => {
    if (!checkWorker) return;
    let mounted = true;
    void prepareOffline(`${base}/service-worker.js`, { type: "module", scope: `${base}/` }).then(
      (result) => {
        if (!mounted) return;
        switch (result.status) {
          case "ready":
            if (isFirstReady(readyKey)) notifications.add("Ready for offline use", "success");
            break;
          case "unsupported":
            notifications.add(
              "Offline unavailable",
              "Use a current browser with service workers and HTTPS. Private browsing can restrict storage.",
              "warning"
            );
            break;
          case "update-ready":
            notifications.add("Offline update ready", update, "info");
            break;
          case "incomplete":
            notifications.add(
              "Offline assets missing",
              `Connect and reload to retry. If this continues, close all app tabs and reopen the app. Do not clear ${storage} data.`,
              "warning"
            );
            break;
          case "failed":
            notifications.add("Offline setup failed", offlineError(result.error, storage), "error");
            break;
        }
      }
    );
    return () => {
      mounted = false;
    };
  });

  let wasOnline: boolean | undefined;
  $effect(() => {
    const online = isOnline();
    untrack(() => {
      if (!online) {
        notifications.add(
          "Network offline",
          `Local ${storage} operations do not need a server.`,
          "info"
        );
      } else if (wasOnline === false) {
        notifications.add("Back online", "success");
      }
    });
    wasOnline = online;
  });
}

function isFirstReady(key: string): boolean {
  try {
    if (localStorage.getItem(key) !== null) return false;
    localStorage.setItem(key, "true");
  } catch {
    // Denied or full storage must not hide the notice.
  }
  return true;
}

function offlineError(cause: unknown, storage: string): string {
  if (cause instanceof DOMException && cause.name === "QuotaExceededError") {
    return `This device has no free space. Free space outside this app, then reload to retry. Do not delete ${storage} data.`;
  }
  if (
    cause instanceof DOMException &&
    (cause.name === "SecurityError" || cause.name === "NotAllowedError")
  ) {
    return `Local storage is denied. Allow site storage and use a normal browser profile, then reload to retry. Do not clear existing ${storage} data.`;
  }
  return `Connect, allow site storage, free space if needed, then reload to retry. Close all app tabs to finish an update. Do not clear ${storage} data.`;
}
