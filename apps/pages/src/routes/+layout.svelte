<script lang="ts">
	import "@ofsdk/ui/theme.css";

	import { getTheme } from "@ofsdk/svelte-headless";
	import type { LayoutProps } from "./$types";

	let { children }: LayoutProps = $props();

	$effect(() => {
		if (getTheme() === "dark") {
			document.documentElement.classList.add("dark");
		} else {
			document.documentElement.classList.remove("dark");
		}
	});
</script>

{@render children()}
