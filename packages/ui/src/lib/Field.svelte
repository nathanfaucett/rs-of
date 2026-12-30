<script lang="ts" module>
    import type { Snippet } from "svelte";

    export interface FormFieldProps {
        id?: string;
        group?: boolean;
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
    import { fieldLabelVariants, fieldRequiredVariants, fieldVariants } from "./field-variants";

    let {
        id,
        group = false,
        name,
        disabled = false,
        invalid = false,
        label,
        description,
        required = false,
        issues = [],
        children,
    }: FormFieldProps = $props();

    const generatedId = $props.id();
    const fieldId = $derived(id ?? generatedId);
    const descriptionId = $derived(`${fieldId}-description`);
    const messageId = $derived(`${fieldId}-message`);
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
        {#if group}
            <span id="{fieldId}-label" class={fieldLabelVariants()}>
                {label}{#if required}<span class={fieldRequiredVariants()} aria-hidden="true"></span>{/if}
            </span>
        {:else}
            <FormLabel {required}>{label}</FormLabel>
        {/if}
    {/if}
    {#if description}
        <FormDescription id={descriptionId}>{description}</FormDescription>
    {/if}
    {#if group}
        <fieldset id={fieldId} tabindex="-1"
            class="rounded-md focus:ring-2 focus:ring-ring"
            aria-labelledby={label ? `${fieldId}-label` : undefined}
            aria-describedby={context["aria-describedby"]}
            data-invalid-group={showInvalid || undefined}>
            {@render children({ disabled })}
        </fieldset>
    {:else}
        {@render children(context)}
    {/if}
    {#if issues.length > 0}
        <FormMessage id={messageId}>
            {#each issues as issue, index (index)}
                <span class="block">{issue.message}</span>
            {/each}
        </FormMessage>
    {/if}
</div>
