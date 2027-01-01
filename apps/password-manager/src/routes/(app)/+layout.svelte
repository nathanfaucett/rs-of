<script lang="ts">
	import { onMount } from "svelte";
	import { afterNavigate, goto } from "$app/navigation";
	import { page } from "$app/state";
	import { unlockPage } from "$lib/shared/state/return-page";
	import { vaultStateModule } from "$lib/shared/state/vault.svelte";
	import type { LayoutProps } from "./$types";
	import NavSidebar from "./layout/NavSidebar.svelte";
	import PageError from "./layout/PageError.svelte";

	afterNavigate(({ to }) => {
		if (!to?.url.hash) document.getElementById("main-content")?.scrollTo(0, 0);
	});

	let { children }: LayoutProps = $props();
	let vaultData = $derived(vaultStateModule.vaultData);
	let vaultStatus = $derived(vaultStateModule.state.status);

	// Initialize vault state if not already initialized
	onMount(() => {
		if (vaultStatus === "loading") {
			void vaultStateModule.init();
		}
	});

	// Ask for unlock, then return to the protected route
	$effect(() => {
		const isProtected = page.route.id?.startsWith("/(app)/vault") ||
			page.route.id === "/(app)/trash" ||
						page.route.id === "/(app)/tools/import" ||
						page.route.id === "/(app)/tools/export";
		if (!isProtected) return;
		// Don't redirect while loading - wait for vault to initialize
		if (vaultStatus === "loading") return;
		// Redirect if vault is not unlocked (select-vault, locked, create-vault, etc.)
		if (!vaultData) {
			void goto(unlockPage(), { replaceState: true });
		}
	});
</script>

<NavSidebar>
	<div class={["mx-auto w-full max-w-5xl min-w-0", page.route.id === "/(app)/vault" && "h-full"]}>
		<svelte:boundary onerror={(error) => console.error(error)}>
			{@render children()}
			{#snippet failed(_error, reset)}<PageError {reset} />{/snippet}
		</svelte:boundary>
	</div>
</NavSidebar>
