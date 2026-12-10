<script lang="ts" module>
    import type { Snippet } from "svelte";
    import type { HTMLSelectAttributes } from "svelte/elements";

    export interface SelectProps extends HTMLSelectAttributes {
        class?: string;
        children?: Snippet;
    }
</script>

<script lang="ts">
    import { cn } from "./util/cn";

    let {
        value = $bindable(),
        class: className,
        children,
        ...rest
    }: SelectProps = $props();
</script>

<!--
    A native <select> styled with the shared tokens. Native semantics (option
    elements, bind:value, form submission) are kept on purpose; the SDK's
    custom listbox select is available as UiSdk.Select for new components.
-->
<select bind:value class={cn("select", className)} {...rest}>
    {@render children?.()}
</select>
