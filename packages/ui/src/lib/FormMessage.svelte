<script lang="ts" module>
    import type { Snippet } from "svelte";
    import type { HTMLAttributes } from "svelte/elements";

    export interface FormMessageProps extends HTMLAttributes<HTMLParagraphElement> {
        children?: Snippet;
    }
</script>

<script lang="ts">
    import { fieldIssuesVariants } from "./field-variants";
    import { cn } from "./util/cn";

    let { class: className, children, ...rest }: FormMessageProps = $props();
</script>

<p class={cn(fieldIssuesVariants(), className)} {...rest} aria-live="polite">
    {@render children?.()}
</p>
