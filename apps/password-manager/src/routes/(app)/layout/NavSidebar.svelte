<script lang="ts">
	import { ArrowLeftRight, Download, KeyRound, Lock, Settings, Trash2, Upload, Wrench } from "@lucide/svelte";
	import { Button, Sidebar, type SidebarItem } from "@ofsdk/ui";
	import type { Snippet } from "svelte";
	import { onMount } from "svelte";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { app } from "$lib/app";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import SyncStatus from "$lib/vault/components/SyncStatus.svelte";

	let { children }: { children: Snippet } = $props();

	onMount(() => {
		if (vaultStateModule.state.status === "loading") {
			void vaultStateModule.init();
		}
	});

	const vault = $derived(vaultStateModule.vaultData?.vault);
	function active(href: string) {
		return page.url.pathname === href || page.url.pathname.startsWith(`${href}/`);
	}

	const items = $derived<SidebarItem[]>([
		{ href: resolve("/vault"), label: "Vault", icon: Lock, active: active(resolve("/vault")) },
		{
			label: "Tools",
			icon: Wrench,
			active: page.route.id?.startsWith("/(app)/tools/") ?? false,
			children: [
				{ href: resolve("/tools/generate"), label: "Password generator", icon: KeyRound, active: active(resolve("/tools/generate")) },
				{ href: resolve("/tools/import"), label: "Import items", icon: Upload, active: active(resolve("/tools/import")), visible: Boolean(vault) },
				{ href: resolve("/tools/export"), label: "Export vault", icon: Download, active: active(resolve("/tools/export")), visible: Boolean(vault) },
			],
		},
		{ href: resolve("/trash"), label: "Trash", icon: Trash2, active: active(resolve("/trash")), visible: Boolean(vault) },
		{ href: resolve("/settings"), label: "Settings", icon: Settings, active: active(resolve("/settings")) },
	]);
</script>

{#snippet brand()}
	<a
		href={resolve("/")}
		class="flex min-w-0 items-center gap-3 rounded-lg focus-visible:outline-2 focus-visible:outline-ring"
	>
		<span class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground"
			><Lock class="size-5" aria-hidden="true" /></span
		>
		<span data-rail-text class="min-w-0">
			<span class="block truncate font-semibold">Password Manager</span>
			{#if vault}<span class="block truncate text-xs text-muted-foreground">{vault.name}</span>{/if}
		</span>
	</a>
{/snippet}

{#snippet switchVault(iconOnly: boolean)}
	{#if vaultStateModule.canSwitchVaults()}
		<Button variant="secondary" size={iconOnly ? "icon" : "md"} class={iconOnly ? "" : "w-full"}
			type="button" aria-label="Switch vault" onclick={() => void goto(`${resolve("/")}?switch`)}>
			<ArrowLeftRight class="size-4 shrink-0" aria-hidden="true" />
			{#if !iconOnly}<span data-rail-text>Switch vault</span>{/if}
		</Button>
	{/if}
{/snippet}

{#snippet footer()}
	<div class="px-3 pt-3"><SyncStatus showDevices /></div>
	{#if vault}
		<div class="grid gap-2 p-3">
			{@render switchVault(false)}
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
	<div class="max-w-30"><SyncStatus /></div>
	{@render switchVault(true)}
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
	collapsedKey={app.name("sidebar-collapsed")}
	breakpoint="lg"
	label="Main navigation"
	mainClass="min-h-0 min-w-0 flex-1 overflow-auto overscroll-contain p-3 sm:p-5 lg:p-6"
>
	{@render children()}
</Sidebar>
