<script lang="ts">
import { isOnline, prepareOffline } from "@ofsdk/svelte-headless";
import { onMount, untrack } from "svelte";
import { dev } from "$app/environment";
import { base } from "$app/paths";
import { isExtension } from "../runtime";
import { notifications } from "../state/notifications.svelte";
import { checkOfflineAssets, offlineError } from "./offline";

async function check() {
    const result = await prepareOffline(
        `${base}/service-worker.js`,
        { type: "module", scope: `${base}/` },
        checkOfflineAssets,
    );
    switch (result.status) {
        case "ready":
            // Silently ready — no notification needed.
            break;
        case "unsupported":
            notifications.add("Offline unavailable", "Use a current browser with service workers and HTTPS. Private browsing can restrict storage.", "warning");
            break;
        case "update-ready":
            notifications.add("Offline update ready", "Lock your vault and close all app tabs, then reopen to use the new version.", "info");
            break;
        case "incomplete":
            notifications.add("Offline assets missing", "Connect and retry. If this continues, install the latest deployment after closing all app tabs. Do not clear vault storage.", "warning");
            break;
        case "failed":
            notifications.add("Offline setup failed", offlineError(result.error), "error");
            break;
    }
}

onMount(() => {
    // Extension pages are always local; the web offline cache does not apply.
    if (!dev && !isExtension) void check();
});

let wasOnline: boolean | undefined;
$effect(() => {
    if (dev) return;
    const online = isOnline();
    const previous = wasOnline;
    wasOnline = online;
    untrack(() => {
        if (!online) {
            notifications.add("Network offline", "Local vault operations do not need a server.", "info");
        } else if (previous === false) {
            notifications.add("Back online", "success");
        }
    });
});
</script>
