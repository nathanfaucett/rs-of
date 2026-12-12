<script lang="ts">
import { Lock, Settings, Trash2, Vault } from "@lucide/svelte";
import { Button } from "@ofsdk/ui";
import type { Snippet } from "svelte";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";

let { children }: { children: Snippet } = $props();
const vault = $derived(vaultStateModule.vaultData?.vault);
const destinations = [
    { href: "/vault", label: "Vault", icon: Vault },
    { href: "/trash", label: "Trash", icon: Trash2 },
    { href: "/settings", label: "Settings", icon: Settings },
] as const;
</script>

{#snippet brand()}
    <a href={resolve("/")} class="flex min-w-0 items-center gap-3 rounded-lg focus-visible:outline-2 focus-visible:outline-ring">
        <span class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground"><Vault class="size-5" aria-hidden="true" /></span>
        <span class="min-w-0">
            <span class="block truncate font-semibold">Password Manager</span>
            {#if vault}<span class="block truncate text-xs text-muted-foreground">{vault.name}</span>{/if}
        </span>
    </a>
{/snippet}

{#snippet navigation()}
    <nav aria-label="Main navigation" class="flex justify-around gap-1 lg:flex-col lg:p-3">
        {#each destinations as destination (destination.href)}
            {#if vault || destination.href === "/settings"}
                {@const active = page.url.pathname === resolve(destination.href) || page.url.pathname.startsWith(`${resolve(destination.href)}/`)}
                <a href={resolve(destination.href)} aria-current={active ? "page" : undefined}
                    class={["flex min-h-12 flex-1 flex-col items-center justify-center gap-1 rounded-lg px-3 text-xs font-medium focus-visible:outline-2 focus-visible:outline-ring lg:min-h-10 lg:flex-row lg:justify-start lg:gap-3 lg:text-sm", active ? "bg-primary/10 text-primary" : "text-muted-foreground hover:bg-accent hover:text-foreground"]}>
                    <destination.icon class="size-5" aria-hidden="true" />
                    {destination.label}
                </a>
            {/if}
        {/each}
    </nav>
{/snippet}

<aside class="hidden w-60 shrink-0 flex-col border-r bg-card lg:flex">
    <div class="p-4">{@render brand()}</div>
    {@render navigation()}
    <div class="mt-auto">
        <SyncStatus />
        {#if vault}
            <div class="p-3">
                <Button variant="secondary" class="w-full" type="button" onclick={() => void vaultStateModule.lockVault()}>
                    <Lock class="size-4" aria-hidden="true" />Lock vault
                </Button>
            </div>
        {/if}
    </div>
</aside>
<div class="flex min-h-0 min-w-0 flex-1 flex-col">
    <header class="flex shrink-0 items-center justify-between gap-2 border-b bg-card px-4 py-2 lg:hidden">
        {@render brand()}
        {#if vault}
            <Button variant="secondary" size="icon" type="button" aria-label="Lock vault" onclick={() => void vaultStateModule.lockVault()}>
                <Lock class="size-4" aria-hidden="true" />
            </Button>
        {/if}
    </header>
    {@render children()}
    <div class="shrink-0 border-t bg-card px-2 pb-[env(safe-area-inset-bottom)] lg:hidden">{@render navigation()}</div>
</div>
