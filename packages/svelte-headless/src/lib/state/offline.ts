import { isOnline } from "./online.svelte";

export type OfflineReadiness =
  | { status: "unsupported" | "update-ready" | "ready" | "incomplete" }
  | { status: "failed"; error: unknown };

function waitForInstall(worker: ServiceWorker, registration: ServiceWorkerRegistration) {
  return new Promise<void>((resolve, reject) => {
    const timeout = setTimeout(() => {
      worker.removeEventListener("statechange", changed);
      reject(new Error("Offline install timed out"));
    }, 30000);
    function changed() {
      const { state } = worker;
      if (
        state !== "activated" &&
        state !== "redundant" &&
        !(state === "installed" && registration.active)
      )
        return;
      clearTimeout(timeout);
      worker.removeEventListener("statechange", changed);
      if (state === "redundant") reject(new Error("Offline install failed"));
      else resolve();
    }
    worker.addEventListener("statechange", changed);
    changed();
  });
}

export async function prepareOffline(
  scriptURL: string,
  options: RegistrationOptions,
  checkAssets: (worker: ServiceWorker) => Promise<boolean>
): Promise<OfflineReadiness> {
  if (typeof navigator === "undefined" || !navigator.serviceWorker) {
    return { status: "unsupported" };
  }
  try {
    const workers = navigator.serviceWorker;
    const registration = isOnline()
      ? await workers.register(scriptURL, options)
      : await workers.getRegistration(options.scope);
    if (registration?.installing) await waitForInstall(registration.installing, registration);
    if (registration?.waiting) return { status: "update-ready" };
    if (!registration?.active) throw new Error("Offline worker unavailable");
    return { status: (await checkAssets(registration.active)) ? "ready" : "incomplete" };
  } catch (error) {
    return { status: "failed", error };
  }
}
