<script lang="ts" module>
	export interface PageHeaderProps {
		title: string;
		description?: string;
		actions?: import("svelte").Snippet;
	}
</script>

<script lang="ts">
	let { title, description, actions }: PageHeaderProps = $props();
</script>

<header class="flex flex-wrap items-start justify-between gap-4">
	<div class="min-w-0">
		<h1 class="text-xl font-semibold tracking-tight">{title}</h1>
		{#if description}<p class="mt-1 text-sm text-muted-foreground">{description}</p>{/if}
	</div>
	{#if actions}<div class="flex flex-wrap items-center gap-2">{@render actions()}</div>{/if}
</header>
