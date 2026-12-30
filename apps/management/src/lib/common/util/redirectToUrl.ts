import { openUrl } from "@tauri-apps/plugin-opener";
import { isManagementHost } from "$lib/common/util/managementHost";

export async function redirectToUrl(url: URL | string) {
  if (isManagementHost()) {
    await openUrl(url);
  } else {
    window.location.href = url.toString();
  }
}
