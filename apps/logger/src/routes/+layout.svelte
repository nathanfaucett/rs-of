<script lang="ts">
import "@ofsdk/ui/theme.css";
import "$lib/ui/logger.css";

import { getTheme } from "@ofsdk/svelte-headless";
import { Notifications } from "@ofsdk/ui";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import favicon from "$lib/assets/favicon.svg";
import { application } from "$lib/auth/application.svelte";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import { notifications } from "$lib/state/notifications.svelte";
import OfflineStatus from "$lib/ui/OfflineStatus.svelte";
import type { LayoutProps } from "./$types";

let { children }: LayoutProps = $props();

onMount(() => {
    if (location.pathname !== resolve("/callback")) void application.restore();
    void reminderService.start();
});

$effect(() => {
    if (getTheme() === "dark") {
        document.documentElement.classList.add("dark");
    } else {
        document.documentElement.classList.remove("dark");
    }
});
</script>

<svelte:head>
	<link rel="icon" href={favicon} />
</svelte:head>

<OfflineStatus />
{@render children()}
<Notifications {notifications} />
