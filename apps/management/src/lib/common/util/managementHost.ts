import { isTauri } from "@tauri-apps/api/core";

// Other Tauri apps also load the web sign-in page in their WebView.
export function isManagementHost(): boolean {
  return Boolean(import.meta.env["TAURI_MANAGEMENT"]) && isTauri();
}
