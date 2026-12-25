<script lang="ts">
import "@ofsdk/ui/theme.css";

import { getTheme } from "@ofsdk/svelte-headless";
import { Notifications } from "@ofsdk/ui";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import favicon from "$lib/assets/favicon.svg";
import { application } from "$lib/auth/application.svelte";
import OfflineStatus from "$lib/shared/offline/OfflineStatus.svelte";
import { isExtension } from "$lib/shared/runtime";
import { notifications } from "$lib/shared/state/notifications.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { LayoutProps } from "./$types";

let { children }: LayoutProps = $props();
const isPopup = isExtension && new URLSearchParams(location.search).has("popup");

function checkInactivity() {
    if (isExtension) void vaultStateModule.checkSession()?.catch(() => {});
    else vaultStateModule.vaultData?.inactivity.check();
}

function recordActivity(event: Event) {
    if (!event.isTrusted) return;
    if (isExtension) {
        void vaultStateModule.checkSession(true)?.catch(() => {});
    } else vaultStateModule.vaultData?.inactivity.activity();
}

onMount(() => {
    const root = document.documentElement;
    root.classList.toggle("extension", isExtension);
    root.classList.toggle("extension-popup", isPopup);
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
{#if isPopup}
    <div class="shrink-0 px-4 py-2 text-right">
        <a class="underline" href={chrome.runtime.getURL("index.html")} target="_blank"
            rel="noopener" data-sveltekit-reload onclick={(event) => { if (!event.isTrusted) event.preventDefault(); }}>
            Open full app in a tab
        </a>
    </div>
{/if}
{@render children()}

<Notifications {notifications} />

<style>
    :global(:root) {
        color-scheme: light;
        --background: oklch(0.98 0.008 254);
        --primary: oklch(0.45 0.15 260);
        --ring: oklch(0.57 0.15 260);
    }
    :global(:root.dark) {
        color-scheme: dark;
        --background: oklch(0.17 0.015 260);
        --card: oklch(0.22 0.018 260);
        --primary: oklch(0.79 0.12 254);
        --primary-foreground: oklch(0.19 0.03 260);
        --ring: oklch(0.7 0.12 254);
    }
</style>
