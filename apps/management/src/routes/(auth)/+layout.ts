import { FetchError, ResponseError, type UserInfo } from "@ofsdk/idp-client";
import { error, redirect } from "@sveltejs/kit";
import { resolve } from "$app/paths";
import { afterSigninRedirect } from "$lib/common/state/afterSigninRedirect.svelte";
import { ensureTauriDeviceApiUrl } from "$lib/common/state/deviceClient.svelte";
import {
  ensureTauriIdpApiUrl,
  getIdpApiUrl,
  idpApiForLoad,
} from "$lib/common/state/idpClient.svelte";
import { ensureTauriManagementApiUrl } from "$lib/common/state/managementClient.svelte";
import { nodeSetupStatus } from "$lib/common/state/nodeSetup";
import {
  clearOidcSession,
  ensureOidcClientId,
  getOidcClient,
  isCurrentOidcClient,
} from "$lib/common/state/oidc.svelte";
import { observeOnboarding } from "$lib/common/state/onboarding";
import { SessionExpiredError } from "$lib/common/state/sessionAccess";
import { isManagementHost } from "$lib/common/util/managementHost";
import type { LayoutLoad } from "./$types";

export const prerender = false;

export const load = (async (event) => {
  await event.parent();

  if (!isManagementHost() && !getIdpApiUrl()) redirect(302, resolve("/setup/installation"));
  const node = await nodeSetupStatus(event.fetch);
  if (node && node.route !== "/signin") redirect(302, resolve(node.route));
  const observation = await observeOnboarding(node, event.fetch);
  if (observation.state !== "ready") redirect(302, resolve("/setup/installation"));
  if (isManagementHost()) {
    await ensureTauriIdpApiUrl(event.fetch);
    await ensureTauriManagementApiUrl(event.fetch);
    await ensureTauriDeviceApiUrl(event.fetch);
  }
  await ensureOidcClientId(observation).catch(() =>
    error(503, "Verified public login Client is unavailable. Retry observation.")
  );

  const base = getIdpApiUrl();
  if (!base) {
    afterSigninRedirect.setURL(event.url);
    redirect(302, resolve("/signin"));
  }

  const oidcClient = getOidcClient();
  const idpApi = idpApiForLoad(base, event.fetch, oidcClient);
  const token = oidcClient.getStoredTokenResponse();
  const { iss: tokenIssuer } = token ?? {};
  let issuer: string | undefined;
  if (isManagementHost() && token?.access_token && tokenIssuer) {
    const metadata = await idpApi
      .openidConfiguration()
      .catch(() =>
        error(
          503,
          "Issuer discovery unavailable. Your session has been preserved. Retry when the selected IdP is reachable."
        )
      );
    if (!metadata.issuer || base !== getIdpApiUrl())
      error(
        502,
        "Selected IdP issuer evidence is unavailable or changed. Your session has been preserved."
      );
    issuer = metadata.issuer;
  }
  if (!token?.access_token || (isManagementHost() && tokenIssuer && tokenIssuer !== issuer)) {
    clearOidcSession();
    afterSigninRedirect.setURL(event.url);
    redirect(302, resolve("/signin"));
  }

  let userInfo: UserInfo;
  try {
    userInfo = await idpApi.userinfo();
  } catch (cause) {
    if (
      cause instanceof SessionExpiredError &&
      isCurrentOidcClient(oidcClient) &&
      !oidcClient.getStoredTokenResponse()
    ) {
      afterSigninRedirect.setURL(event.url);
      redirect(302, resolve("/signin"));
    }
    if (cause instanceof ResponseError) {
      const status = cause.response.status;
      const body =
        status === 400
          ? await cause.response
              .clone()
              .json()
              .catch(() => null)
          : null;
      if (status === 401 || status === 403 || body?.error === "invalid_grant") {
        clearOidcSession();
        afterSigninRedirect.setURL(event.url);
        redirect(302, resolve("/signin"));
      }
    }
    if (
      cause instanceof FetchError ||
      (cause instanceof ResponseError && cause.response.status >= 500)
    ) {
      error(
        503,
        "Authentication service unavailable. Your session has been preserved. Retry when the service is reachable."
      );
    }
    error(
      502,
      "Unable to verify your session. Your session has been preserved, but access is not granted. Retry to verify it again."
    );
  }
  if (typeof userInfo?.sub !== "string" || !userInfo.sub.trim()) {
    error(
      502,
      "Unable to verify your session. Your session has been preserved, but access is not granted. Retry to verify it again."
    );
  }
  return { userInfo: { ...userInfo } };
}) satisfies LayoutLoad;
