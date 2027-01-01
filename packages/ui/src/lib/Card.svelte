<script lang="ts" module>
    import type { Snippet } from "svelte";

    export type CardTone = "default" | "subtle" | "danger";

    export interface CardProps {
        title?: string;
        description?: string;
        tone?: CardTone;
        /** The rendered title element, for focus management. */
        heading?: HTMLHeadingElement | undefined;
        actions?: Snippet;
        children: Snippet;
    }
</script>

<script lang="ts">
    import {
        cardActionsVariants,
        cardBodyVariants,
        cardDescriptionVariants,
        cardHeaderVariants,
        cardHeadingVariants,
        cardTitleVariants,
        cardVariants,
    } from "./card-variants";
    import { cn } from "./util/cn";

    let {
        title,
        description,
        tone = "default",
        heading = $bindable(undefined),
        actions,
        children,
    }: CardProps = $props();

    const headingId = $props.id();
</script>

<section
    class={cn(cardVariants({ tone }))}
    aria-labelledby={title ? headingId : undefined}
>
    {#if title || description || actions}
        <header class={cn(cardHeaderVariants())}>
            <div class={cn(cardHeadingVariants())}>
                {#if title}<h2 bind:this={heading} id={headingId} tabindex="-1" class={cn(cardTitleVariants())}>
                        {title}
                    </h2>{/if}
                {#if description}<p class={cn(cardDescriptionVariants())}>
                        {description}
                    </p>{/if}
            </div>
            {#if actions}<div class={cn(cardActionsVariants())}>
                    {@render actions()}
                </div>{/if}
        </header>
    {/if}
    <div class={cn(cardBodyVariants())}>
        {@render children()}
    </div>
</section>
