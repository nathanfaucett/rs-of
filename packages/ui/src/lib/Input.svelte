<script lang="ts" module>
    import type { TextControlProps } from "@ui-sdk/svelte/input";
    import type { HTMLInputAttributes } from "svelte/elements";

    export interface InputProps
        extends
            Omit<
                HTMLInputAttributes,
                "value" | "defaultValue" | "disabled" | "readOnly" | "required"
            >,
            Omit<
                TextControlProps,
                "value" | "disabled" | "readOnly" | "required"
            > {
        /** The text. `null` is treated as empty. Bind with `bind:value`. */
        value?: string | null;
        disabled?: boolean | null;
        readOnly?: boolean | null;
        required?: boolean | null;
    }
</script>

<script lang="ts">
    import { Input as SDKInput } from "@ui-sdk/svelte/input";
    import { cn } from "./util/cn";

    let {
        value = $bindable(),
        class: className,
        disabled,
        readOnly,
        required,
        ...rest
    }: InputProps = $props();
</script>

<SDKInput
    value={value ?? undefined}
    onValueChange={(next: string) => {
        value = next;
    }}
    disabled={disabled ?? undefined}
    readOnly={readOnly ?? undefined}
    required={required ?? undefined}
    class={cn("input", className)}
    {...rest}
/>
