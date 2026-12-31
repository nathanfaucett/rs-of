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
			{@const current = page.route.id === route}
			<a {href} class={buttonVariants({ variant: current ? "secondary" : "ghost", size: "md" })} aria-current={current ? "page" : undefined}>{label}</a>
		{/each}
	</nav>
	{@render children()}
	{#if !vaultStateModule.vaultData}
		<div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Back to vault selector</a></div>
	{/if}
</div>
