<script lang="ts">
import { onMount } from "svelte";
import { afterNavigate, goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import type { LayoutProps } from "./$types";
import NavSidebar from "./layout/NavSidebar.svelte";

let main: HTMLElement;
afterNavigate(() => main?.scrollTo(0, 0));

let { children }: LayoutProps = $props();
let vaultData = $derived(vaultStateModule.vaultData);
let vaultStatus = $derived(vaultStateModule.state.status);

// Initialize vault state if not already initialized
onMount(() => {
    if (vaultStatus === "loading") {
        void vaultStateModule.init();
    }
});

// Redirect to root if vault is locked and accessing protected route
$effect(() => {
    const isProtected = page.route.id?.startsWith("/(app)/vault") ||
        page.route.id === "/(app)/trash";
    if (!isProtected) return;
    // Don't redirect while loading - wait for vault to initialize
    if (vaultStatus === "loading") return;
    // Redirect if vault is not unlocked (select-vault, locked, create-vault, etc.)
    if (!vaultData) {
        // Only redirect if we're not already on the root
        if (page.url.pathname !== "/") {
            void goto(resolve("/"));
        }
    }
});</script>

<a href="#main-content" class="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-card focus:p-3">Skip to content</a>
<div class="flex h-full min-h-0 flex-col lg:flex-row">
    <NavSidebar>
        <main id="main-content" bind:this={main} tabindex="-1" class="min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain px-4 py-5 sm:px-6 lg:px-8 lg:py-7">
            <div class="mx-auto w-full max-w-5xl min-w-0">
                {@render children()}
            </div>
        </main>
    </NavSidebar>
</div>
