<script lang="ts">
import { useOfflineNotices } from "@ofsdk/svelte-headless";
import { dev } from "$app/environment";
import { base } from "$app/paths";
import { notifications } from "$lib/state/notifications.svelte";

if (!dev) {
    useOfflineNotices({
        base,
        notifications,
        storage: "Logger",
        update: "Close all app tabs, then reopen to use the new version.",
    });
}
</script>
