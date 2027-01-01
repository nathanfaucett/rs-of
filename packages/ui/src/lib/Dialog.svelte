<script lang="ts" module>
	import type { Snippet } from "svelte";

	export interface DialogProps {
		open?: boolean;
		title: string;
		description?: string;
		onclose?: () => void;
		/** Where focus goes after the dialog closes. Without an element, focus returns to the opener. */
		finalFocus?: () => HTMLElement | null | undefined;
		class?: string;
		children: Snippet;
	}
</script>

<script lang="ts">
	import XIcon from "@lucide/svelte/icons/x";
	import {
		DialogBackdrop,
		DialogClose,
		DialogContent,
		DialogDescription,
		DialogTitle,
		Dialog as SDKDialog,
	} from "@ui-sdk/svelte/dialog";
	import { dialogBackdropVariants, dialogBodyVariants, dialogCloseVariants, dialogContentVariants, dialogDescriptionVariants, dialogHeaderVariants, dialogTitleVariants } from "./dialog-variants";
	import { cn } from "./util/cn";

	let {
		open = $bindable(false),
		title,
		description,
		onclose,
		finalFocus,
		class: className,
		children,
	}: DialogProps = $props();

	export function show() {
		open = true;
	}

	export function close() {
		open = false;
	}
</script>

<SDKDialog
	bind:open
	onOpenChange={(next: boolean) => {
		if (!next) onclose?.();
	}}
>
	<DialogBackdrop class={cn(dialogBackdropVariants())} />
	<DialogContent {finalFocus} class={cn(dialogContentVariants(), className)}>
		<div class={cn(dialogHeaderVariants())}>
			<DialogTitle class={cn(dialogTitleVariants())}>{title}</DialogTitle>
			<DialogClose class={cn(dialogCloseVariants())} aria-label="Close">
				<XIcon class="size-5" aria-hidden="true" />
			</DialogClose>
		</div>
		<div class={cn(dialogBodyVariants())}>
			{#if description}
				<DialogDescription class={cn(dialogDescriptionVariants())}>
					{description}
				</DialogDescription>
			{/if}
			{@render children()}
		</div>
	</DialogContent>
</SDKDialog>
