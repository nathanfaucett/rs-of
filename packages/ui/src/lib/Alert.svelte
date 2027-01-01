<script lang="ts" module>
	export type AlertTone = "info" | "success" | "warning" | "danger";

	export interface AlertProps {
		tone?: AlertTone;
		/** False keeps screen readers from announcing a message that stays on the page. */
		live?: boolean;
		title?: string;
		children?: import("svelte").Snippet;
		actions?: import("svelte").Snippet;
	}
</script>

<script lang="ts">
	import CircleCheck from "@lucide/svelte/icons/circle-check";
	import CircleX from "@lucide/svelte/icons/circle-x";
	import Info from "@lucide/svelte/icons/info";
	import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
	import { alertBodyVariants, alertContentVariants, alertIconVariants, alertTitleVariants, alertVariants } from "./alert-variants";
	import { cn } from "./util/cn";

	let { tone = "info", live = true, title, children, actions }: AlertProps = $props();

	const icons = {
		info: Info,
		success: CircleCheck,
		warning: TriangleAlert,
		danger: CircleX,
	};
	const Icon = $derived(icons[tone]);
</script>

<div class={cn(alertVariants({ tone }))} role={!live ? "note" : tone === "danger" ? "alert" : "status"}>
	<Icon class={cn(alertIconVariants({ tone }))} aria-hidden="true" />
	<div class={cn(alertContentVariants())}>
		{#if title}<p class={cn(alertTitleVariants())}>{title}</p>{/if}
		{#if children}<div class={cn(alertBodyVariants())}>{@render children()}</div>{/if}
	</div>
	{#if actions}{@render actions()}{/if}
</div>
