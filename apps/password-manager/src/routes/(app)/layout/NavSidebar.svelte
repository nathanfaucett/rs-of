<script lang="ts">
	import { KeyRound, Lock, Settings, Trash2, Vault } from "@lucide/svelte";
	import { Button, Sidebar } from "@ofsdk/ui";
	import type { Snippet } from "svelte";
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import SyncStatus from "$lib/vault/components/SyncStatus.svelte";

	let { children }: { children: Snippet } = $props();

	onMount(() => {
		if (vaultStateModule.state.status === "loading") {
			void vaultStateModule.init();
		}
	});

	const vault = $derived(vaultStateModule.vaultData?.vault);
	const destinations = [
		{ href: "/vault", label: "Vault", icon: Vault },
		{ href: "/generate", label: "Generate", icon: KeyRound },
		{ href: "/trash", label: "Trash", icon: Trash2 },
		{ href: "/settings", label: "Settings", icon: Settings },
	] as const;

	const items = $derived(
		destinations.map((destination) => ({
			href: resolve(destination.href),
			label: destination.label,
			icon: destination.icon,
			visible: Boolean(vault) || destination.href !== "/trash",
			active:
				page.url.pathname === resolve(destination.href) ||
				page.url.pathname.startsWith(`${resolve(destination.href)}/`),
		})),
	);
</script>

{#snippet brand()}
	<a
		href={resolve("/")}
		class="flex min-w-0 items-center gap-3 rounded-lg focus-visible:outline-2 focus-visible:outline-ring"
	>
		<span class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground"
			><Vault class="size-5" aria-hidden="true" /></span
		>
		<span data-rail-text class="min-w-0">
			<span class="block truncate font-semibold">Password Manager</span>
			{#if vault}<span class="block truncate text-xs text-muted-foreground">{vault.name}</span>{/if}
		</span>
	</a>
{/snippet}

{#snippet footer()}
	<SyncStatus />
	{#if vault}
		<div class="p-3">
			<Button
				variant="secondary"
				class="w-full"
				type="button"
				onclick={() => void vaultStateModule.lockVault()}
			>
				<Lock class="size-4 shrink-0" aria-hidden="true" /><span data-rail-text>Lock vault</span>
			</Button>
		</div>
	{/if}
{/snippet}

{#snippet headerActions()}
	{#if vault}
		<Button
			variant="secondary"
			size="icon"
			type="button"
			aria-label="Lock vault"
			onclick={() => void vaultStateModule.lockVault()}
		>
			<Lock class="size-4" aria-hidden="true" />
		</Button>
	{/if}
{/snippet}

<Sidebar
	{items}
	{brand}
	{footer}
	{headerActions}
	collapsedKey="password-manager:sidebar-collapsed"
	breakpoint="lg"
	label="Main navigation"
	mainClass="min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain p-3 sm:p-5 lg:p-6"
>
	{@render children()}
</Sidebar>
