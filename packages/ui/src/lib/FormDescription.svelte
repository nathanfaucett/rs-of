<script lang="ts" module>
    import type { Snippet } from "svelte";
    import type { HTMLAttributes } from "svelte/elements";

    export interface FormDescriptionProps extends HTMLAttributes<HTMLParagraphElement> {
        children?: Snippet;
    }
</script>

<script lang="ts">
    import { fieldDescriptionVariants } from "./field-variants";
    import { cn } from "./util/cn";

    let {
        class: className,
        children,
        ...rest
    }: FormDescriptionProps = $props();
</script>

<p class={cn(fieldDescriptionVariants(), className)} {...rest}>
    {@render children?.()}
</p>
