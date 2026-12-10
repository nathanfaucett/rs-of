import { redirect } from "@sveltejs/kit";
import { resolve } from "$app/paths";
import { isTauri } from "@tauri-apps/api/core";
import { ensureTauriIdpApiUrl, getIdpApiUrl } from "$lib/common/state/idpClient.svelte";
import { nodeSetupStatus } from "$lib/common/state/nodeSetup";
import { ensureOidcClientId } from "$lib/common/state/oidc.svelte";
import { observeOnboarding } from "$lib/common/state/onboarding";
import type { PageLoad } from "./$types";

export const load: PageLoad = async ({ fetch }) => {
  if (!isTauri() && !getIdpApiUrl()) throw redirect(302, resolve("/config"));
  const node = await nodeSetupStatus(fetch);
  if (node && node.route !== "/signin") redirect(302, resolve(node.route));
  const observation = await observeOnboarding(node, fetch);
  if (observation.state !== "ready")
    throw redirect(302, resolve("/setup/installation"));
  if (isTauri()) await ensureTauriIdpApiUrl(fetch);
  await ensureOidcClientId(observation);
};
