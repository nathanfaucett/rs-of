<script lang="ts">
import "../app.css";

import { getTheme } from "@ofsdk/svelte-headless";
import { onMount } from "svelte";
import favicon from "$lib/assets/favicon.svg";
import { authState } from "$lib/auth/auth.svelte";
import Notifications from "$lib/shared/components/Notifications.svelte";
import OfflineStatus from "$lib/shared/offline/OfflineStatus.svelte";
import { syncStateModule } from "$lib/shared/state/sync.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { LayoutProps } from "./$types";

let { children }: LayoutProps = $props();

function checkInactivity() {
    vaultStateModule.vaultData?.inactivity.check();
}

function recordActivity() {
    vaultStateModule.vaultData?.inactivity.activity();
}

function resume() {
    checkInactivity();
    void syncStateModule.synchronize();
}

onMount(() => {
    let mounted = true;
    const unwatchSession = authState.watchSession((ended, previous) => {
        if (ended) {
            void syncStateModule.closeSync();
            void vaultStateModule.showVaultSelector();
        } else if (previous && authState.hasVerifiedToken(previous)) {
            void syncStateModule.synchronize();
        } else {
            void syncStateModule.closeSync();
        }
    });
    void authState.initialize().then(() => {
        if (mounted) void syncStateModule.synchronize();
    });
    return () => {
        mounted = false;
        unwatchSession();
        void syncStateModule.closeSync();
    };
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

<svelte:window onstorage={authState.checkStoredSession} onfocus={resume} onpageshow={resume} ononline={resume} onpagehide={() => void syncStateModule.closeSync()} />
<svelte:document onvisibilitychange={() => { if (!document.hidden) resume(); }} onpointerdown={recordActivity} onkeydown={recordActivity} oninput={recordActivity} />

<OfflineStatus />
{@render children()}
{#if authState.isAuthenticated}
  <Notifications />
{/if}
