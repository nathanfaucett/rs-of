<script lang="ts" module>
    import type { ChangeDetails } from "@ui-sdk/core";
    import type {
        CheckboxCheckedChangeReason,
        CheckboxOptions,
        CheckedState,
    } from "@ui-sdk/svelte/checkbox";

    export interface CheckboxProps extends CheckboxOptions {
        id?: string | undefined;
        class?: string | null | undefined;
        "aria-label"?: string | undefined;
        "aria-labelledby"?: string | undefined;
        "aria-describedby"?: string | undefined;
        checked?: CheckedState | undefined;
        defaultChecked?: CheckedState | undefined;
        onCheckedChange?:
            | ((
                  checked: CheckedState,
                  details: ChangeDetails<CheckboxCheckedChangeReason>,
              ) => void)
            | undefined;
    }
</script>

<script lang="ts">
    import {
        CheckboxIndicator,
        Checkbox as SDKCheckbox,
    } from "@ui-sdk/svelte/checkbox";
    import { checkboxVariants } from "./checkbox-variants";
    import { cn } from "./util/cn";

    let {
        class: className,
        checked = $bindable(undefined),
        ...rest
    }: CheckboxProps = $props();
</script>

<SDKCheckbox class={cn(checkboxVariants(), className)} bind:checked {...rest}>
    <CheckboxIndicator
        class="flex items-center justify-center text-primary-foreground"
        keepMounted
        aria-hidden="true"
    >
        <svg
            class="hidden size-3 group-data-[checked]:block"
            aria-hidden="true"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="3"
            stroke-linecap="round"
            stroke-linejoin="round"
        >
            <path d="M20 6 9 17l-5-5" />
        </svg>
        <svg
            class="hidden size-3 group-data-[indeterminate]:block"
            aria-hidden="true"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="3"
            stroke-linecap="round"
        >
            <path d="M5 12h14" />
        </svg>
    </CheckboxIndicator>
</SDKCheckbox>
