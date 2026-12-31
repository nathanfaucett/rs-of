<script lang="ts">
	import LayoutList from "@lucide/svelte/icons/layout-list";
	import Notebook from "@lucide/svelte/icons/notebook";
	import Plus from "@lucide/svelte/icons/plus";
	import Settings from "@lucide/svelte/icons/settings";
	import { buttonVariants, cn, Sidebar } from "@ofsdk/ui";
	import { onMount, type Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { app } from "$lib/app";
	import { addEntry } from "$lib/state/add-entry.svelte";
	import { createLogDialog } from "$lib/state/create-log-dialog.svelte";
	import { loggerState } from "$lib/state/logger.svelte";
	import CreateLogDialog from "./CreateLogDialog.svelte";
	import SyncStatus from "./SyncStatus.svelte";

	let { children }: { children: Snippet } = $props();

	onMount(() => {
		void loggerState.start().catch(() => {});
	});

	let collapsed = $state(false);

	const onHome = $derived(page.url.pathname === resolve("/"));
	const onSettings = $derived(page.url.pathname === resolve("/settings"));
	const logsPrefix = resolve("/logs/");
	/** The Log history, not its settings page: only there does the bar add an Entry. */
	const onLogHistory = $derived(
		page.url.pathname.startsWith(logsPrefix) &&
			!page.url.pathname.slice(logsPrefix.length).includes("/")
	);
	const logId = $derived(page.params.id);

	const items = $derived([
		{ href: resolve("/"), label: "All Logs", icon: LayoutList, active: onHome },
		{
			href: resolve("/settings"),
			label: "Settings",
			icon: Settings,
			active: onSettings,
		},
	]);

	function navClass(active: boolean, mobile = false) {
		return cn(
			"flex items-center justify-center gap-2 rounded-lg text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
			mobile ? "min-h-12 flex-col gap-1 text-xs" : "min-h-10 justify-start px-3",
			active ? "bg-primary/10 text-primary" : "text-muted-foreground hover:bg-accent hover:text-foreground"
		);
	}
</script>

{#snippet brand()}
	<a
		class={cn("flex min-w-0 items-center gap-3 rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring", collapsed ? "p-0" : "px-2 py-2")}
		href={resolve("/")}
	>
		<span class="flex size-10 shrink-0 items-center justify-center rounded-xl bg-primary text-primary-foreground">
			<Notebook class="size-5" aria-hidden="true" />
		</span>
		<span data-rail-text class="min-w-0">
			<span class="block text-lg font-semibold tracking-tight">Logger</span>
			<span class="block text-xs text-muted-foreground">Your personal record</span>
		</span>
	</a>
{/snippet}

{#snippet railActions()}
	<button class={buttonVariants({ variant: "default", class: "mt-1 w-full" })} type="button" onclick={() => createLogDialog.show()}>
		<Plus class="size-4 shrink-0" aria-hidden="true" />
		<span data-rail-text>New Log</span>
	</button>
{/snippet}

{#snippet railSection()}
	{#if !collapsed && loggerState.logs.length > 0}
		<div class="mt-7">
			<p class="px-3 text-xs font-semibold uppercase tracking-wider text-muted-foreground">Your Logs</p>
			<nav class="mt-2 flex flex-col gap-1" aria-label="Your logs">
				{#each loggerState.logs as log (log.id)}
					{@const active = page.params.id === log.id}
					<a
						class={cn(navClass(active), "min-w-0")}
						href={resolve(`/logs/${log.id}`)}
						aria-current={active ? "page" : undefined}
					>
						<Notebook class="size-4 shrink-0" aria-hidden="true" />
						<span class="truncate">{log.name}</span>
					</a>
				{/each}
			</nav>
		</div>
	{/if}
{/snippet}

{#snippet mobileNav()}
	<nav class="grid shrink-0 grid-cols-3 gap-1" aria-label="Primary">
		<a class={navClass(onHome, true)} href={resolve("/")} aria-current={onHome ? "page" : undefined}>
			<LayoutList class="size-5" aria-hidden="true" />
			Logs
		</a>
		{#if onLogHistory && logId}
			<button class={navClass(false, true)} type="button" onclick={() => addEntry.show(logId)}>
				<Plus class="size-5" aria-hidden="true" />
				Add Entry
			</button>
		{:else}
			<button class={navClass(false, true)} type="button" onclick={() => createLogDialog.show()}>
				<Plus class="size-5" aria-hidden="true" />
				New Log
			</button>
		{/if}
		<a class={navClass(onSettings, true)} href={resolve("/settings")} aria-current={onSettings ? "page" : undefined}>
			<Settings class="size-5" aria-hidden="true" />
			Settings
		</a>
	</nav>
{/snippet}

<Sidebar
	{items}
	{railActions}
	{railSection}
	{mobileNav}
	{brand}
	bind:collapsed
	collapsedKey={app.name("sidebar-collapsed")}
	breakpoint="md"
	mainClass="overscroll-behavior-contain p-3 sm:p-5 lg:p-6"
>
	{#snippet headerActions()}
		<SyncStatus compact />
	{/snippet}

	{#snippet footer()}
		<div class="px-4 py-3">
			<SyncStatus compact />
		</div>
	{/snippet}

	{@render children()}
</Sidebar>

<CreateLogDialog bind:open={createLogDialog.open} />
