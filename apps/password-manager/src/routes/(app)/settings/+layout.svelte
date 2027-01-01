<script lang="ts">
	import { buttonVariants, PageHeader } from "@ofsdk/ui";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { isExtension } from "$lib/shared/runtime";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import type { LayoutProps } from "./$types";

	let { children }: LayoutProps = $props();

	const sections = [
		// Device invite links open this address.
		{ route: "/(app)/settings", href: resolve("/settings"), label: "Sync and devices" },
		{ route: "/(app)/settings/security", href: resolve("/settings/security"), label: "Security" },
		// The extension cannot manage shared vaults.
		...(isExtension ? [] : [{ route: "/(app)/settings/sharing", href: resolve("/settings/sharing"), label: "Sharing" }]),
	];
</script>

<div class="grid w-full min-w-0 gap-6">
	<PageHeader title="Settings" />
	<nav aria-label="Settings sections" class="flex flex-wrap gap-2">
		{#each sections as { route, href, label } (route)}
			<a {href} aria-current={page.route.id === route ? "page" : undefined}
				class="flex min-h-10 items-center rounded-lg px-3 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring aria-[current=page]:bg-primary/10 aria-[current=page]:text-primary">{label}</a>
		{/each}
	</nav>
	{@render children()}
	{#if !vaultStateModule.vaultData}
		<div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Back to vault selector</a></div>
	{/if}
</div>
