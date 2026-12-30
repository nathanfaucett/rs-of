<script lang="ts">
import { useOfflineNotices } from "@ofsdk/svelte-headless";
import { dev } from "$app/environment";
import { base } from "$app/paths";
import { isExtension } from "../runtime";
import { notifications } from "../state/notifications.svelte";

if (!dev) {
    useOfflineNotices({
        base,
        notifications,
        storage: "vault",
        update: "Lock your vault and close all app tabs, then reopen to use the new version.",
        checkWorker: !isExtension && !import.meta.env["TAURI"],
    });
}
</script>
