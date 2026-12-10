<script lang="ts" module>
    import type {
        ButtonActionDetails,
        ButtonOptions,
    } from "@ui-sdk/svelte/button";
    import type { HTMLButtonAttributes } from "svelte/elements";

    export type ButtonVariant =
        "primary" | "secondary" | "ghost" | "danger" | "warning";
    export type ButtonSize = "sm" | "md" | "lg" | "icon";

    export interface ButtonProps
        extends
            Omit<HTMLButtonAttributes, "type" | "onclick" | "disabled">,
            ButtonOptions {
        variant?: ButtonVariant;
        size?: ButtonSize;
        /** The rendered `<button>` element, for focus management. */
        element?: HTMLButtonElement | undefined;
        onclick?: (
            event: MouseEvent & { currentTarget: HTMLButtonElement },
            details: ButtonActionDetails,
        ) => unknown;
    }
</script>

<script lang="ts">
    import { Button as SDKButton } from "@ui-sdk/svelte/button";
    import { cn } from "./util/cn";

    let {
        variant,
        size,
        class: className,
        element = $bindable(undefined),
        onclick,
        ...rest
    }: ButtonProps = $props();
</script>

<SDKButton
    class={cn(
        "btn",
        variant && `btn-${variant}`,
        size && `btn-${size}`,
        className,
    )}
    {...rest}
    onclick={onclick
        ? (event, details) =>
              onclick(
                  event as MouseEvent & { currentTarget: HTMLButtonElement },
                  details,
              )
        : undefined}
>
    {#snippet render({ props, state, children })}
        <button type="button" {...props} bind:this={element}>
            {@render children?.(state)}
        </button>
    {/snippet}
</SDKButton>
