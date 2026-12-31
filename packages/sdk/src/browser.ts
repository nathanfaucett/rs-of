import { ApplicationSdk, type ApplicationSyncStatus, type SdkOptions } from "./index.js";

export type BrowserApplicationSdkOptions = {
  nodeOrigin: string;
  idpBaseUrl?: string;
  storageBaseUrl?: string;
  clientId?: string;
  /** Defaults to the app's base URL, so two apps on one origin stay separate Applications. */
  applicationUri?: string;
  redirectUri: string;
  name: string;
  oidcStorage?: SdkOptions["oidcStorage"];
  scopes?: string;
  onSyncStatus?: (status: ApplicationSyncStatus) => void;
};

export class NodeSetupRequiredError extends Error {
  override name = "NodeSetupRequiredError";

  constructor() {
    super("Finish Node setup before signing in.");
  }
}

function serviceBase(value: unknown): string {
  if (typeof value !== "string") throw new Error("Missing service URL");
  const url = new URL(value);
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if (
    (url.protocol !== "https:" && !(url.protocol === "http:" && loopback)) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash
  )
    throw new Error("Invalid service URL");
  return url.href.replace(/\/+$/, "");
}

/** The app's base URL. Its callback is directly below it. */
function deployedBase(redirectUri: string): string {
  return new URL(".", redirectUri.replace(/\/+$/, "")).href.replace(/\/+$/, "");
}

export async function discoverNodeServices(nodeOrigin: string) {
  try {
    const node = serviceBase(nodeOrigin);
    if (node !== new URL(node).origin) throw new Error("Expected a Node origin");
    const response = await fetch(`${node}/setup/node`, {
      cache: "no-store",
      credentials: "omit",
      redirect: "error",
      signal: AbortSignal.timeout(5000),
    });
    if (!response.ok) throw new Error("Node descriptor request failed");
    const descriptor = await response.json();
    switch (descriptor?.state) {
      case "ready":
        return {
          idp: serviceBase(descriptor.idp),
          storage: serviceBase(descriptor.storage),
        };
      case "awaiting_choice":
      case "starting":
      case "creating":
      case "joining":
      case "blocked":
        throw new NodeSetupRequiredError();
      default:
        throw new Error("Invalid Node descriptor");
    }
  } catch (error) {
    if (error instanceof NodeSetupRequiredError) throw error;
    throw new Error(
      `Node at ${nodeOrigin} is unavailable or returned an invalid setup descriptor.`
    );
  }
}

/** Resolve service endpoints and create a public browser OAuth Client. */
export async function createBrowserApplicationSdk({
  nodeOrigin,
  idpBaseUrl,
  storageBaseUrl,
  clientId,
  applicationUri,
  redirectUri,
  name,
  scopes = "openid profile email storage",
  onSyncStatus,
  oidcStorage,
}: BrowserApplicationSdkOptions): Promise<ApplicationSdk> {
  const redirect = new URL(redirectUri);
  const packaged =
    redirectUri === "tauri://localhost/callback" ||
    redirectUri === "http://tauri.localhost/callback";
  if (packaged) {
    serviceBase(applicationUri);
  } else if (
    !(
      redirect.protocol === "chrome-extension:" &&
      /^[a-p]{32}$/.test(redirect.host) &&
      !redirect.username &&
      !redirect.password &&
      !redirect.search &&
      !redirect.hash &&
      redirect.pathname === "/callback.html"
    )
  ) {
    serviceBase(redirect.origin);
  }
  const selected =
    idpBaseUrl === undefined || storageBaseUrl === undefined
      ? await discoverNodeServices(nodeOrigin)
      : undefined;
  const fixed = clientId === undefined ? {} : { clientId };
  return new ApplicationSdk({
    idpBaseUrl: serviceBase(idpBaseUrl ?? selected?.idp),
    storageBaseUrl: serviceBase(storageBaseUrl ?? selected?.storage),
    disableNativeRequests: true,
    ...(oidcStorage === undefined ? {} : { oidcStorage }),
    ...(onSyncStatus === undefined ? {} : { onSyncStatus }),
    client: {
      ...fixed,
      redirectUri,
      responseType: "code",
      requestTimeoutInSeconds: 10,
      registration: {
        application: { uri: applicationUri ?? deployedBase(redirectUri) },
        ...fixed,
        clientName: name,
        scope: scopes,
        redirectUris: [redirectUri],
        postLogoutRedirectUris: [redirectUri.replace(/\/callback$/, "")],
        grantTypes: clientId
          ? ["authorization_code", "refresh_token"]
          : [
              "authorization_code",
              "refresh_token",
              "urn:ietf:params:oauth:grant-type:token-exchange",
            ],
        responseTypes: ["code"],
        tokenEndpointAuthMethod: "none",
        clientType: "public",
        profile: "web_application",
      },
    },
  });
}
