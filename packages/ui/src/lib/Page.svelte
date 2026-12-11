<script lang="ts" module>
	export type PageWidth = "wide" | "narrow";

	export interface PageProps {
		width?: PageWidth;
		children: import("svelte").Snippet;
	}
</script>

<script lang="ts">
	import { cn } from "./util/cn";

	let { width = "wide", children }: PageProps = $props();
</script>

<div
	class={cn(
		"mx-auto flex w-full max-w-6xl flex-col gap-5 px-4 sm:px-6",
		width === "narrow" && "max-w-xl",
	)}
>
	{@render children()}
</div>
