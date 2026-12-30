import { redirect } from "@sveltejs/kit";
import { resolve } from "$app/paths";
import { getIdpApiUrl } from "$lib/common/state/idpClient.svelte";
import { nodeSetupStatus } from "$lib/common/state/nodeSetup";
import { observeOnboarding } from "$lib/common/state/onboarding";
import { isManagementHost } from "$lib/common/util/managementHost";
import type { PageLoad } from "./$types";

export const load: PageLoad = async ({ fetch }) => {
  if (!isManagementHost() && !getIdpApiUrl()) throw redirect(302, resolve("/config"));
  const node = await nodeSetupStatus(fetch);
  if (node?.route === "/setup/installation") return { unified: true } as const;
  if (node && node.route !== "/signin") redirect(302, resolve(node.route));
  const observation = await observeOnboarding(node, fetch);
  if (node && observation.state === "ready") redirect(302, resolve("/signin"));
  if (
    observation.target.kind === "remote" &&
    observation.state === "blocked" &&
    ["retry", "prerequisite"].includes(observation.action)
  )
    throw redirect(302, resolve("/config"));
  return { unified: false, observation } as const;
};
