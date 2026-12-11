<script lang="ts" module>
    import type { HTMLLabelAttributes } from "svelte/elements";

    export interface FormLabelProps extends HTMLLabelAttributes {
        required?: boolean;
    }
</script>

<script lang="ts">
    import { getContext } from "svelte";
    import type { FormFieldContext } from "./Field.svelte";
    import { FORM_FIELD_KEY } from "./field-context";
    import {
        fieldLabelTextVariants,
        fieldLabelVariants,
        fieldRequiredVariants,
    } from "./field-variants";
    import { cn } from "./util/cn";

    let {
        class: className,
        required = false,
        children,
        ...rest
    }: FormLabelProps = $props();

    const field = getContext<{
        context: FormFieldContext;
    }>(FORM_FIELD_KEY);
</script>

<!-- biome-ignore lint/a11y/noLabelWithoutControl: Label is associated via FormField context -->
<label
    for={field.context.id}
    class={cn(fieldLabelVariants(), className)}
    {...rest}
>
    <span class={fieldLabelTextVariants()}>
        {@render children?.()}
        {#if required}
            <span class={fieldRequiredVariants()} aria-hidden="true"></span>
        {/if}
    </span>
</label>
