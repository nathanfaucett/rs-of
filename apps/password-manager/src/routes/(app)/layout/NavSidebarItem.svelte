<script lang="ts">
import type { Snippet } from "svelte";

interface Props {
	icon: Snippet;
	label: string;
	active?: boolean;
	collapsed?: boolean;
	onclick?: () => void;
	onkeydown?: (e: KeyboardEvent) => void;
}

let { icon, label, active = false, collapsed = false, onclick, onkeydown }: Props = $props();
</script>

<button
	type="button"
	aria-current={active ? "page" : undefined}
	aria-label={label}
	title={collapsed ? label : undefined}
	class="flex w-full items-center gap-3 px-3 py-2 text-sm font-medium transition-colors rounded-lg
		{active ? 'bg-accent text-primary' : 'text-muted-foreground hover:bg-accent hover:text-foreground'}
		{collapsed ? 'justify-center' : 'justify-start'}"
	onclick={onclick}
	onkeydown={onkeydown}
>
	{@render icon()}
	{#if !collapsed}
		<span class="truncate">{label}</span>
	{/if}
</button>
