import { match, resolve } from "$app/paths";
import { page } from "$app/state";

const APP_ROUTES = "/(app)/";
const RETURN_PARAMETER = "return";

/** The unlock page address that returns the User to the current page. */
export function unlockPage(): string {
  const address = page.route.id?.startsWith(APP_ROUTES)
    ? page.url.pathname + page.url.search
    : page.url.searchParams.get(RETURN_PARAMETER);
  const unlock = resolve("/");
  if (!address || address === resolve("/vault")) return unlock;
  return `${unlock}?${new URLSearchParams({ [RETURN_PARAMETER]: address })}`;
}

/** The page to open after unlock: the requested page of this app, or the vault. */
export async function returnPage(): Promise<string> {
  const address = page.url.searchParams.get(RETURN_PARAMETER);
  const url = address ? URL.parse(address, page.url) : null;
  // `match` refuses other origins and unknown pages.
  const route = url && (await match(url));
  return url && route?.id.startsWith(APP_ROUTES) ? url.pathname + url.search : resolve("/vault");
}
