import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { prepareOffline } from "../index";

const { isOnline } = vi.hoisted(() => ({ isOnline: vi.fn() }));
vi.mock("./online.svelte", () => ({ isOnline }));

const worker = {} as ServiceWorker;

function registration(values: Partial<ServiceWorkerRegistration> = {}): ServiceWorkerRegistration {
  return {
    active: worker,
    installing: null,
    waiting: null,
    ...values,
  } as ServiceWorkerRegistration;
}

beforeEach(() => {
  isOnline.mockReturnValue(true);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("prepareOffline", () => {
  it("registers the worker online and checks its active cache", async () => {
    const readyRegistration = registration();
    const register = vi.fn(async () => readyRegistration);
    const getRegistration = vi.fn();
    const checkAssets = vi.fn(async (_worker: ServiceWorker) => true);
    const options = { scope: "/app/", type: "module" } as const;

    vi.stubGlobal("navigator", {
      serviceWorker: { register, getRegistration },
    });

    await expect(prepareOffline("/app/service-worker.js", options, checkAssets)).resolves.toEqual({
      status: "ready",
    });
    expect(register).toHaveBeenCalledWith("/app/service-worker.js", options);
    expect(getRegistration).not.toHaveBeenCalled();
    expect(checkAssets).toHaveBeenCalledWith(worker);
  });

  it("uses the existing registration offline and reports missing assets", async () => {
    isOnline.mockReturnValue(false);
    const offlineRegistration = registration();
    const register = vi.fn();
    const getRegistration = vi.fn(async () => offlineRegistration);
    const checkAssets = vi.fn(async (_worker: ServiceWorker) => false);

    vi.stubGlobal("navigator", {
      serviceWorker: { register, getRegistration },
    });

    await expect(
      prepareOffline("/app/service-worker.js", { scope: "/app/" }, checkAssets)
    ).resolves.toEqual({ status: "incomplete" });
    expect(register).not.toHaveBeenCalled();
    expect(getRegistration).toHaveBeenCalledWith("/app/");
    expect(checkAssets).toHaveBeenCalledWith(worker);
  });

  it("reports a waiting worker as an available update", async () => {
    const waitingWorker = {} as ServiceWorker;
    const register = vi.fn(async () => registration({ waiting: waitingWorker }));
    const checkAssets = vi.fn(async (_worker: ServiceWorker) => true);

    vi.stubGlobal("navigator", {
      serviceWorker: { register, getRegistration: vi.fn() },
    });

    await expect(
      prepareOffline("/app/service-worker.js", { scope: "/app/" }, checkAssets)
    ).resolves.toEqual({ status: "update-ready" });
    expect(checkAssets).not.toHaveBeenCalled();
  });

  it("keeps the original registration error", async () => {
    const error = new DOMException("Registration denied", "SecurityError");
    const register = vi.fn(async () => {
      throw error;
    });

    vi.stubGlobal("navigator", {
      serviceWorker: { register, getRegistration: vi.fn() },
    });

    await expect(
      prepareOffline(
        "/app/service-worker.js",
        { scope: "/app/" },
        vi.fn(async (_worker: ServiceWorker) => true)
      )
    ).resolves.toEqual({ status: "failed", error });
  });

  it("reports unsupported browsers without a service worker API", async () => {
    vi.stubGlobal("navigator", {});

    await expect(
      prepareOffline(
        "/app/service-worker.js",
        { scope: "/app/" },
        vi.fn(async (_worker: ServiceWorker) => true)
      )
    ).resolves.toEqual({ status: "unsupported" });
  });
});

it("checks the active worker's offline assets by default", async () => {
  const active = {
    postMessage(message: string, [port]: MessagePort[]) {
      port?.postMessage({ complete: message === "offline-status" });
      port?.close();
    },
  } as ServiceWorker;
  vi.stubGlobal("navigator", {
    serviceWorker: { register: async () => registration({ active }) },
  });
  await expect(prepareOffline("/service-worker.js", {})).resolves.toEqual({ status: "ready" });
});
