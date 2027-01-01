<script lang="ts">
import { useOfflineNotices } from "@ofsdk/svelte-headless";
import { dev } from "$app/environment";
import { base } from "$app/paths";
import { app } from "$lib/app";
import { notifications } from "$lib/state/notifications.svelte";

if (!dev) {
    useOfflineNotices({
        base,
        notifications,
        storage: "Logger",
        readyKey: app.name("offline-ready"),
        update: "Close all app tabs, then reopen to use the new version.",
    });
}
</script>
