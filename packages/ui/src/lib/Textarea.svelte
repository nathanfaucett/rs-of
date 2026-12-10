<script lang="ts" module>
    import type { TextControlProps } from "@ui-sdk/svelte/textarea";
    import type { HTMLTextareaAttributes } from "svelte/elements";

    export interface TextareaProps
        extends
            Omit<
                HTMLTextareaAttributes,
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
    import { Textarea as SDKTextarea } from "@ui-sdk/svelte/textarea";
    import { cn } from "./util/cn";

    let {
        value = $bindable(),
        class: className,
        disabled,
        readOnly,
        required,
        ...rest
    }: TextareaProps = $props();
</script>

<SDKTextarea
    value={value ?? undefined}
    onValueChange={(next: string) => {
        value = next;
    }}
    disabled={disabled ?? undefined}
    readOnly={readOnly ?? undefined}
    required={required ?? undefined}
    class={cn("textarea", className)}
    {...rest}
/>
