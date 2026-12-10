<script lang="ts" module>
    export interface FieldIssue {
        message: string;
    }

    export interface FieldControl {
        id: string;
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
        Field as SDKField,
    } from "@ui-sdk/svelte/field";
    import { onMount } from "svelte";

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

    const generatedId = $props.id();
    const fieldId = $derived(id ?? generatedId);
    const descriptionId = $derived(
        description ? `${fieldId}-description` : undefined,
    );
    const issuesId = $derived(
        issues.length > 0 ? `${fieldId}-issues` : undefined,
    );

    const describedBy = $derived(
        [descriptionId, issuesId].filter(Boolean).join(" ") || undefined,
    );
    const showInvalid = $derived(invalid || issues.length > 0);
    const requiredState = $derived(required);

    let labelFor = $state("");
    let contentContainer: HTMLDivElement;

    $effect(() => {
        labelFor = fieldId;
    });

    function findAndBindControl() {
        if (!contentContainer) return;
        const control = contentContainer.querySelector(
            "input, select, textarea",
        );
        // biome-ignore lint/complexity/useOptionalChain: control is narrowed by the check
        if (control && control.id && control.id !== labelFor) {
            labelFor = control.id;
        }
    }

    onMount(() => {
        const observer = new MutationObserver(findAndBindControl);
        observer.observe(contentContainer, { childList: true, subtree: true });
        findAndBindControl();
        return () => observer.disconnect();
    });

    const control: FieldControl = $derived({
        id: fieldId,
        "aria-describedby": describedBy,
        "aria-invalid": showInvalid ? true : undefined,
        required: requiredState ? true : undefined,
    });
</script>

<SDKField {name} {disabled} invalid={showInvalid} debug={false}>
    <div class="field-label field-label-text">
        <label for={labelFor}>{label}</label>
        {#if required}<span class="field-required" aria-hidden="true">
                *
            </span>{/if}
    </div>

    {#if description}
        <FieldDescription id={descriptionId}>{description}</FieldDescription>
    {/if}

    {#if issues.length > 0}
        <FieldError id={issuesId} match={true}>
            {#snippet children()}
                <ul class="field-issues">
                    {#each issues as issue, index (index)}
                        <li>{issue.message}</li>
                    {/each}
                </ul>
            {/snippet}
        </FieldError>
    {/if}

    <div bind:this={contentContainer}>
        {@render children(control)}
    </div>
</SDKField>
