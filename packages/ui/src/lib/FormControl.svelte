<script lang="ts" module>
    import type { FormFieldContext } from "./Field.svelte";

    export interface FormControlProps {
        asChild?: boolean;
        children?: import("svelte").Snippet<[FormFieldContext]>;
        class?: string;
    }
</script>

<script lang="ts">
    import { getContext } from "svelte";
    import { FORM_FIELD_KEY } from "./field-context";
    import { cn } from "./util/cn";

    let {
        class: className,
        asChild = false,
        children,
        ...rest
    }: FormControlProps = $props();

    const field = getContext<{
        context: FormFieldContext;
    }>(FORM_FIELD_KEY);
</script>

{#if asChild}
    {@render children?.(field.context)}
{:else}
    <div class={cn(className)} {...rest} {...field.context}>
        {@render children?.(field.context)}
    </div>
{/if}
