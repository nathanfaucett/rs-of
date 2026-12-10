<script lang="ts" module>
    import type { ChangeDetails } from "@ui-sdk/core";
    import type { CheckboxGroupValueChangeReason } from "@ui-sdk/svelte/checkbox";
    import type { HTMLAttributes } from "svelte/elements";

    export interface CheckboxGroupProps
        extends Omit<HTMLAttributes<HTMLDivElement>, "onchange"> {
        value?: string[] | undefined;
        defaultValue?: string[] | undefined;
        allValues?: string[] | undefined;
        disabled?: boolean | undefined;
        readOnly?: boolean | undefined;
        required?: boolean | undefined;
        name?: string | undefined;
        form?: string | undefined;
        onValueChange?:
            | ((
                  value: string[],
                  details: ChangeDetails<CheckboxGroupValueChangeReason>,
              ) => void)
            | undefined;
    }
</script>

<script lang="ts">
    import { CheckboxGroup as SDKCheckboxGroup } from "@ui-sdk/svelte/checkbox";
    import { cn } from "./util/cn";

    let {
        class: className,
        value = $bindable(undefined),
        ...rest
    }: CheckboxGroupProps = $props();
</script>

<SDKCheckboxGroup
    class={cn("checkbox-group", className)}
    bind:value
    {...rest}
/>
