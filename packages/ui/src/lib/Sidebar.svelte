<script lang="ts" module>
    import type { Component, Snippet } from "svelte";

    interface SidebarEntry {
        label: string;
        /** Shorter text for the mobile bottom bar. */
        mobileLabel?: string;
        icon: Component<{
            class?: string;
            size?: number;
            "aria-hidden"?: "true" | boolean;
        }>;
        active: boolean;
        /** Hide an item without changing the nav order. */
        visible?: boolean;
    }

    interface SidebarLink extends SidebarEntry {
        href: string;
    }

    export type SidebarItem = SidebarLink | (SidebarEntry & { children: SidebarLink[] });

    export interface SidebarProps {
        items: SidebarItem[];
        collapsed?: boolean;
        /** Storage key that keeps the rail state between visits. */
        collapsedKey?: string;
        /** Width from which the rail replaces the mobile bars. */
        breakpoint?: "md" | "lg";
        label?: string;
        brand: Snippet;
        /** Actions under the brand inside the rail. */
        railActions?: Snippet;
        /** Extra rail content below the primary nav. */
        railSection?: Snippet;
        /** Rail bottom content. */
        footer?: Snippet;
        /** Mobile header content after the brand. */
        headerActions?: Snippet;
        /** Replaces the default mobile bottom bar. */
        mobileNav?: Snippet;
        mainClass?: string;
        children: Snippet;
    }
</script>

<script lang="ts">
    import ChevronDown from "@lucide/svelte/icons/chevron-down";
    import ChevronLeft from "@lucide/svelte/icons/chevron-left";
    import ChevronRight from "@lucide/svelte/icons/chevron-right";
    import { untrack } from "svelte";
    import { cn } from "./util/cn";

    let {
        items,
        collapsed = $bindable(false),
        collapsedKey,
        breakpoint = "md",
        label = "Primary",
        brand,
        railActions,
        railSection,
        footer,
        headerActions,
        mobileNav,
        mainClass,
        children,
    }: SidebarProps = $props();

    const shownItems = $derived(items.filter((item) => item.visible !== false));
    const rails = $derived(collapsed ? "w-16" : "w-64");
    // Static literals only: Tailwind cannot generate a class from an interpolated value.
    const shellRow = $derived(
        breakpoint === "lg" ? "lg:flex-row" : "md:flex-row",
    );

    // The rail state restores before the first paint, so it never flashes open.
    untrack(() => {
        if (collapsedKey === undefined || typeof localStorage === "undefined")
            return;
        const restoredRail = localStorage.getItem(collapsedKey);
        if (restoredRail !== null) collapsed = restoredRail === "true";
    });
    $effect(() => {
        if (typeof localStorage === "undefined" || collapsedKey === undefined)
            return;
        localStorage.setItem(collapsedKey, String(collapsed));
    });

    function toggle() {
        collapsed = !collapsed;
    }
</script>

{#snippet destination(item: SidebarItem, mobile: boolean)}
    {@const iconOnly = !mobile && collapsed}
    {@const control = cn(
        "flex min-w-0 items-center rounded-lg font-medium motion-safe:transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
        mobile ? "min-h-12 flex-col justify-center gap-1 px-3 text-xs" : "min-h-10 gap-3 px-3 text-sm",
        iconOnly && "justify-center",
        item.active ? "bg-primary/10 text-primary" : "text-muted-foreground hover:bg-accent hover:text-foreground",
    )}
    {#snippet caption()}
        <item.icon class={mobile ? "size-5 shrink-0" : "size-4 shrink-0"} aria-hidden="true" />
        <span class={iconOnly ? "sr-only" : "truncate"}>{mobile ? (item.mobileLabel ?? item.label) : item.label}</span>
    {/snippet}
    {#if "children" in item}
        <details class={cn("group/nav", mobile ? "relative" : !collapsed && "w-full")} open={!mobile && item.active}>
            <summary class={cn(control, "cursor-pointer list-none [&::-webkit-details-marker]:hidden")} title={iconOnly ? item.label : undefined}>
                {@render caption()}
                {#if !mobile && !collapsed}
                    <ChevronDown class="ml-auto size-4 shrink-0 group-open/nav:rotate-180" aria-hidden="true" />
                {/if}
            </summary>
            <ul class={cn(
                "m-0 list-none p-1",
                mobile ? "absolute bottom-full left-0 z-20 mb-2 w-max rounded-lg border bg-card shadow-lg" : collapsed ? "" : "ml-5 border-l pl-2",
            )}>
                {#each item.children.filter((child) => child.visible !== false) as child (child.href)}
                    <li>
                        <a href={child.href} aria-current={child.active ? "page" : undefined}
                            title={iconOnly ? child.label : undefined}
                            class={cn("flex min-h-10 items-center gap-2 rounded-lg px-2 text-sm text-muted-foreground hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring aria-[current=page]:bg-primary/10 aria-[current=page]:text-primary", iconOnly && "justify-center")}
                            onclick={(event) => { if (mobile) event.currentTarget.closest("details")?.removeAttribute("open"); }}>
                            <child.icon class="size-4 shrink-0" aria-hidden="true" />
                            <span class={iconOnly ? "sr-only" : undefined}>{child.label}</span>
                        </a>
                    </li>
                {/each}
            </ul>
        </details>
    {:else}
        <a href={item.href} aria-current={item.active ? "page" : undefined} title={iconOnly ? item.label : undefined} class={control}>
            {@render caption()}
        </a>
    {/if}
{/snippet}

<a
    class="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-card focus:p-3"
    href="#main-content"
>
    Skip to content
</a>

<div
    class={cn(
        "flex h-dvh min-h-0 w-full flex-col bg-background text-foreground",
        shellRow,
    )}
>
    <aside
        class={cn(
            "hidden shrink-0 flex-col border-r border-border bg-card motion-safe:transition-[width]",
            breakpoint === "lg" ? "lg:flex" : "md:flex",
            rails,
        )}
    >
        <div
            class={cn(
                "flex flex-col gap-3",
                collapsed ? "items-center p-3" : "p-4",
                collapsed && "[&_[data-rail-text]]:sr-only",
            )}
        >
            {@render brand()}
            {#if railActions}
                <div
                    class={cn(
                        "w-full",
                        collapsed && "[&_[data-rail-text]]:sr-only",
                    )}
                >
                    {@render railActions()}
                </div>
            {/if}
        </div>

        <div
            class="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto overflow-x-hidden px-3 pb-3"
        >
            <nav
                class={cn("flex flex-col gap-1", collapsed && "items-center")}
                aria-label={label}
            >
                {#each shownItems as item (item.label)}
                    {@render destination(item, false)}
                {/each}
            </nav>
            {#if railSection}{@render railSection()}{/if}
        </div>

        <div class="flex flex-col">
            {#if footer}
                <div
                    class={cn(
                        "border-t border-border",
                        collapsed && "[&_[data-rail-text]]:sr-only",
                    )}
                >
                    {@render footer()}
                </div>
            {/if}
            <div class="border-t border-border p-2">
                <button
                    type="button"
                    class={cn(
                        "group relative flex min-h-10 px-3 w-full items-center rounded-lg text-sm font-medium text-muted-foreground motion-safe:transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                        collapsed ? "justify-center" : "gap-3",
                    )}
                    aria-expanded={!collapsed}
                    aria-label={collapsed ? "Open sidebar" : "Collapse sidebar"}
                    title={collapsed ? "Open sidebar" : undefined}
                    onclick={toggle}
                >
                    {#if collapsed}
                        <ChevronRight
                            class="size-4 shrink-0"
                            aria-hidden="true"
                        />
                        <span class="sr-only">Open sidebar</span>
                    {:else}
                        <ChevronLeft
                            class="size-4 shrink-0"
                            aria-hidden="true"
                        />
                        <span data-rail-text>Collapse sidebar</span>
                    {/if}
                </button>
            </div>
        </div>
    </aside>

    <div class="flex min-h-0 min-w-0 flex-1 flex-col">
        <header
            class={cn(
                "flex h-16 shrink-0 items-center justify-between gap-2 border-b border-border bg-card px-4",
                breakpoint === "lg" ? "lg:hidden" : "md:hidden",
            )}
        >
            {@render brand()}
            {#if headerActions}<div class="flex shrink-0 items-center gap-2">
                    {@render headerActions()}
                </div>{/if}
        </header>

        <main
            id="main-content"
            tabindex="-1"
            class={cn("min-h-0 flex-1 overflow-y-auto focus-visible:-outline-offset-2", mainClass)}
        >
            {@render children()}
        </main>

        {#if mobileNav}
            <div
                class={cn(
                    "shrink-0 border-t border-border bg-card px-2 pb-[env(safe-area-inset-bottom)]",
                    breakpoint === "lg" ? "lg:hidden" : "md:hidden",
                )}
            >
                {@render mobileNav()}
            </div>
        {:else}
            <nav
                aria-label={label}
                class={cn(
                    "grid shrink-0 gap-1 border-t border-border bg-card px-2 pb-[env(safe-area-inset-bottom)]",
                    breakpoint === "lg" ? "lg:hidden" : "md:hidden",
                )}
                style="grid-template-columns: repeat({shownItems.length}, minmax(0, 1fr))"
            >
                {#each shownItems as item (item.label)}
                    {@render destination(item, true)}
                {/each}
            </nav>
        {/if}
    </div>
</div>
