<script lang="ts" module>
    import type { Snippet } from "svelte";

    export interface FormFieldProps {
        id?: string;
        name?: string;
        disabled?: boolean;
        invalid?: boolean;
        label?: string;
        description?: string;
        required?: boolean;
        issues?: readonly { message: string }[];
        children: Snippet<[FormFieldContext]>;
    }

    export interface FormFieldContext {
        id?: string;
        "aria-describedby"?: string;
        "aria-invalid"?: boolean;
        required?: boolean;
        disabled?: boolean;
    }
</script>

<script lang="ts">
    import { setContext } from "svelte";
    import FormDescription from "./FormDescription.svelte";
    import FormLabel from "./FormLabel.svelte";
    import FormMessage from "./FormMessage.svelte";
    import { FORM_FIELD_KEY } from "./field-context";
    import { fieldVariants } from "./field-variants";

    let {
        id,
        name,
        disabled = false,
        invalid = false,
        label,
        description,
        required = false,
        issues = [],
        children,
    }: FormFieldProps = $props();

    const fieldId = $props.id();
    const descriptionId = `${fieldId}-description`;
    const messageId = `${fieldId}-message`;
    const showInvalid = $derived(invalid || issues.length > 0);
    const context = $derived<FormFieldContext>({
        id: fieldId,
        "aria-describedby":
            [
                description ? descriptionId : undefined,
                issues.length > 0 ? messageId : undefined,
            ]
                .filter(Boolean)
                .join(" ") || undefined,
        "aria-invalid": showInvalid || undefined,
        required: required || undefined,
        disabled: disabled || undefined,
    });

    setContext(FORM_FIELD_KEY, {
        get context() {
            return context;
        },
    });
</script>

<div
    class={fieldVariants()}
    data-name={name}
    data-disabled={disabled || undefined}
    data-invalid={showInvalid || undefined}
>
    {#if label}
        <FormLabel {required}>{label}</FormLabel>
    {/if}
    {#if description}
        <FormDescription id={descriptionId}>{description}</FormDescription>
    {/if}
    {@render children?.(context)}
    {#if issues.length > 0}
        <FormMessage id={messageId}>
            {#each issues as issue, index (index)}
                <span class="block">{issue.message}</span>
            {/each}
        </FormMessage>
    {/if}
</div>
