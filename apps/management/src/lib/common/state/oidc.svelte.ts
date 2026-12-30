import { OidcClient } from "@ofsdk/oidc-client";
import { browser } from "$app/environment";
import { env } from "$env/dynamic/public";
import icon256x256Png from "$lib/assets/icon256x256.png";
import { isManagementHost } from "$lib/common/util/managementHost";
import { createdClients } from "./createdClients.svelte";
import { getIdpApiUrl } from "./idpClient.svelte";
import { type OnboardingObservation, observeOnboarding } from "./onboarding";
import { requireSessionAccessToken } from "./sessionAccess";

let storedClient: OidcClient | undefined;
let webLogin = $state.raw<{ base: string; clientId: string }>();
const CLIENT_ID = $derived(
  webLogin && webLogin.base === getIdpApiUrl()?.replace(/\/$/, "") ? webLogin.clientId : undefined
);

export async function ensureOidcClientId(observation?: OnboardingObservation): Promise<string> {
  const snapshot = observation ?? (await observeOnboarding());
  const base = getIdpApiUrl()?.replace(/\/$/, "");
  if (snapshot.state !== "ready" || snapshot.target.idp !== base)
    throw new Error("Verified public login Client is unavailable");
  const clientId = snapshot.loginClient.client_id;
  if (webLogin?.base !== base || webLogin.clientId !== clientId) webLogin = { base, clientId };
  return clientId;
}

const appUrl = $derived(env["PUBLIC_URL"] ?? (browser ? location.origin : ""));
const oidcClient = $derived.by(() => {
  const authority = getIdpApiUrl();
  const { PUBLIC_OIDC_APPLICATION_URI: applicationUri = "local.aicacia.com" } = env;
  if (!authority) throw new Error("An IdP endpoint is required");
  return new OidcClient({
    projectOwned: true,
    projectOwnedPasswordLogin: CLIENT_ID !== undefined,
    clientConfig: {
      authority,
      redirectUri: `${appUrl}/callback`,
      ...(CLIENT_ID === undefined ? {} : { clientId: CLIENT_ID }),
      responseType: "code",
      registration: {
        application: {
          uri: applicationUri,
        },
        ...(CLIENT_ID === undefined ? {} : { clientId: CLIENT_ID }),
        clientName: "IdP",
        scope: "openid profile address offline email phone",
        redirectUris: [`${appUrl}/callback`],
        postLogoutRedirectUris: [`${appUrl}/logout`],
        logoUri: `${appUrl}${icon256x256Png}`,
        clientUri: `${appUrl}`,
        policyUri: `${appUrl}/policy`,
        tosUri: `${appUrl}/terms`,
        profile: "web_application",
        clientType: "public",
        tokenEndpointAuthMethod: "none",
        grantTypes: ["authorization_code", "refresh_token"],
        responseTypes: ["code"],
        accessTokenExpiry: 3600,
        refreshTokenExpiry: 604800,
      },
    },
    fetch,
    disableNativeRequests: true,
    storage: isManagementHost() ? "memory" : "local",
  });
});

export function getOidcClient() {
  storedClient = oidcClient;
  return storedClient;
}

export function isCurrentOidcClient(client: OidcClient): boolean {
  return Boolean(getIdpApiUrl()) && client === oidcClient;
}

export function oidcSessionAccessToken(client: OidcClient): Promise<string> {
  return requireSessionAccessToken(
    client,
    () => isCurrentOidcClient(client),
    () => {
      createdClients.clear();
      client.clearStoredTokenResponse();
    }
  );
}

export function clearOidcSession(): void {
  createdClients.clear();
  storedClient?.clearStoredTokenResponse();
  webLogin = undefined;
  if (isManagementHost()) {
    if (typeof window === "undefined") return;
    const storage = window.localStorage;
    for (let index = storage.length - 1; index >= 0; index--) {
      const key = storage.key(index);
      if (key?.startsWith("oidc.token:") || key?.startsWith("oidc.pkce:")) {
        storage.removeItem(key);
      }
    }
  } else if (!storedClient && typeof window !== "undefined") {
    const authority = getIdpApiUrl()?.replace(/\/$/, "");
    if (authority) {
      window.localStorage.removeItem(`oidc.token:${authority}:response`);
    }
  }
}
