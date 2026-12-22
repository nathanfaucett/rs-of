export const serviceOwners = ["idp", "management", "device", "storage"] as const;
export type ServiceOwner = (typeof serviceOwners)[number];
export type ServiceApiUrls = Record<ServiceOwner, string>;
const nodeSetupStates = ["awaiting_choice", "starting", "creating", "joining", "blocked", "ready"];

const serviceNames: Record<ServiceOwner, string> = {
  idp: "idp-server",
  management: "management-server",
  device: "device-server",
  storage: "storage-server",
};

const loopbackHosts = ["localhost", "127.0.0.1", "[::1]"];
function isLoopback(url: URL): boolean {
  return loopbackHosts.includes(url.hostname);
}
function checkUrl(url: URL): void {
  if (
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    !(url.protocol === "https:" || (url.protocol === "http:" && isLoopback(url)))
  )
    throw new Error("A valid HTTPS or loopback HTTP service URL is required");
}
export function normalizeOrigin(input: string): string {
  const value = input.trim();
  const url = new URL(value.includes("://") ? value : `https://${value}`);
  checkUrl(url);
  if (url.pathname !== "/") throw new Error("Enter an origin without a path");
  return url.origin;
}
export function serviceUrlFromOrigin(origin: string, owner: ServiceOwner): string {
  return new URL(`/${owner}`, normalizeOrigin(origin)).href;
}
export function configuredServiceUrl(
  input: string | undefined,
  owner: ServiceOwner
): string | undefined {
  const value = input?.trim();
  if (!value) return undefined;
  const url = new URL(value.includes("://") ? value : `https://${value}`);
  checkUrl(url);
  return url.pathname === "/" ? serviceUrlFromOrigin(url.origin, owner) : normalizeBase(url.href);
}
function normalizeBase(base: string): string {
  const url = new URL(base);
  checkUrl(url);
  return url.href.replace(/\/+$/, "");
}

async function readServiceName(base: string, fetchApi: typeof fetch): Promise<string | null> {
  try {
    const response = await fetchApi(`${normalizeBase(base)}/version`, {
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      headers: { Accept: "application/json" },
    });
    if (!response.ok) return null;
    const version: unknown = await response.json();
    if (
      typeof version !== "object" ||
      version === null ||
      !("name" in version) ||
      typeof version.name !== "string"
    )
      return null;
    return version.name;
  } catch {
    return null;
  }
}

export async function validateServiceApiUrl(
  base: string,
  owner: ServiceOwner,
  fetchApi: typeof fetch = fetch
): Promise<boolean> {
  if (!base) return false;
  return (await readServiceName(base, fetchApi)) === serviceNames[owner];
}

export async function readNodeDescriptor(origin: string, fetchApi: typeof fetch = fetch) {
  const response = await fetchApi(`${origin}/setup/node`, {
    cache: "no-store",
    credentials: "omit",
    redirect: "error",
    signal: AbortSignal.timeout(5000),
  }).catch(() => undefined);
  return response?.ok ? response.json().catch(() => undefined) : undefined;
}

export async function discoverNodeServices(
  input: string,
  fetchApi: typeof fetch = fetch
): Promise<ServiceApiUrls | null> {
  let origin: string;
  try {
    origin = normalizeOrigin(input);
  } catch {
    return null;
  }
  const descriptor = await readNodeDescriptor(origin, fetchApi);
  if (typeof descriptor?.state !== "string" || !nodeSetupStates.includes(descriptor.state)) {
    return null;
  }
  return {
    idp: serviceUrlFromOrigin(origin, "idp"),
    management: serviceUrlFromOrigin(origin, "management"),
    device: serviceUrlFromOrigin(origin, "device"),
    storage: serviceUrlFromOrigin(origin, "storage"),
  };
}
