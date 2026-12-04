export function offlineError(cause: unknown): string {
  if (cause instanceof DOMException && cause.name === "QuotaExceededError") {
    return "Storage is full. Free space outside this app, then retry. Do not delete vault storage. Keep an external backup.";
  }
  if (
    cause instanceof DOMException &&
    (cause.name === "SecurityError" || cause.name === "NotAllowedError")
  ) {
    return "Local storage is denied. Allow site storage and use a normal browser profile, then retry. Do not clear existing vault data.";
  }
  return "Offline setup failed. Connect, allow site storage, free storage space if needed, and retry. Close all app tabs to finish an update. The previous cached version and vault storage are not reset.";
}

export function checkOfflineAssets(worker: ServiceWorker): Promise<boolean> {
  return new Promise<boolean>((resolve, reject) => {
    const channel = new MessageChannel();
    const timeout = setTimeout(() => {
      channel.port1.close();
      reject(new Error("Offline check timed out"));
    }, 10000);
    channel.port1.onmessage = (event) => {
      clearTimeout(timeout);
      channel.port1.close();
      resolve(event.data.complete === true);
    };
    worker.postMessage("offline-status", [channel.port2]);
  });
}
