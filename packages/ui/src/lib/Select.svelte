<script lang="ts" module>
    import type { Snippet } from "svelte";
    import type { HTMLSelectAttributes } from "svelte/elements";

    export interface SelectProps extends HTMLSelectAttributes {
        class?: string;
        children?: Snippet;
    }
</script>

<script lang="ts">
    import { ChevronDown } from "@lucide/svelte";
    import { selectVariants } from "./input-variants";
    import { cn } from "./util/cn";

    let {
        value = $bindable(),
        class: className,
        children,
        id,
        ...rest
    }: SelectProps = $props();
</script>

<!--
	A native <select> styled with the shared tokens. Native semantics (option
	elements, bind:value, form submission) are kept on purpose; the SDK's
	custom listbox select is available as UiSdk.Select for new components.
-->
<div class="relative w-full">
    <select bind:value class={cn(selectVariants(), className)} {id} {...rest}>
        {@render children?.()}
    </select>
    <ChevronDown
        class="pointer-events-none absolute right-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground"
        aria-hidden="true"
    />
</div>
