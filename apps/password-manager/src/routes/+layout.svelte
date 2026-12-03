<script lang="ts">
import "../app.css";

import { getTheme } from "@ofsdk/svelte-headless";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import favicon from "$lib/assets/favicon.svg";
import { application } from "$lib/auth/application.svelte";
import Notifications from "$lib/shared/components/Notifications.svelte";
import OfflineStatus from "$lib/shared/offline/OfflineStatus.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { LayoutProps } from "./$types";

let { children }: LayoutProps = $props();

function checkInactivity() {
    vaultStateModule.vaultData?.inactivity.check();
}

function recordActivity() {
    vaultStateModule.vaultData?.inactivity.activity();
}

onMount(() => {
    if (location.pathname !== resolve("/callback")) void application.restore();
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

<svelte:window onfocus={checkInactivity} onpageshow={checkInactivity} />
<svelte:document onvisibilitychange={() => { if (!document.hidden) checkInactivity(); }} onpointerdown={recordActivity} onkeydown={recordActivity} oninput={recordActivity} />

<OfflineStatus />
{@render children()}
{#if application.isAuthenticated}
  <Notifications />
{/if}
