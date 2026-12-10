<script lang="ts" module>
    export interface FieldIssue {
        message: string;
    }

    /**
     * What the `children` snippet receives. The SDK field assigns the
     * control's `id` and wires `aria-labelledby`, `aria-describedby`, and
     * `aria-invalid` itself, so the snippet only forwards the native states.
     */
    export interface FieldControl {
        id?: string | undefined;
        "aria-describedby"?: string | undefined;
        "aria-invalid"?: boolean | undefined;
        required?: boolean | undefined;
    }

    export interface FieldProps {
        id?: string;
        name?: string;
        label: string;
        description?: string;
        issues?: readonly FieldIssue[];
        required?: boolean;
        disabled?: boolean;
        invalid?: boolean;
        children: import("svelte").Snippet<[FieldControl]>;
    }
</script>

<script lang="ts">
    import {
        FieldDescription,
        FieldError,
        FieldLabel,
        Field as SDKField,
    } from "@ui-sdk/svelte/field";

    let {
        id,
        name,
        label,
        description,
        issues = [],
        required = false,
        disabled = false,
        invalid = false,
        children,
    }: FieldProps = $props();

    const showInvalid = $derived(invalid || issues.length > 0);

    const control: FieldControl = $derived({
        required: required ? true : undefined,
    });
</script>

<SDKField {id} {name} {disabled} invalid={showInvalid} debug={false}>
    <div class="field-label field-label-text">
        <FieldLabel>{label}</FieldLabel>
        {#if required}<span class="field-required" aria-hidden="true">
                *
            </span>{/if}
    </div>

    {#if description}
        <FieldDescription class="field-description">
            {description}
        </FieldDescription>
    {/if}

    {#if issues.length > 0}
        <FieldError match={true}>
            {#snippet children()}
                <ul class="field-issues">
                    {#each issues as issue, index (index)}
                        <li>{issue.message}</li>
                    {/each}
                </ul>
            {/snippet}
        </FieldError>
    {/if}

    <div>
        {@render children(control)}
    </div>
</SDKField>
