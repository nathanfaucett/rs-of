<script lang="ts" module>
    import type { Component, Snippet } from "svelte";

    export interface SidebarItem {
        href: string;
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
    const tooltip =
        "pointer-events-none absolute left-full top-1/2 z-20 ml-2 hidden -translate-y-1/2 whitespace-nowrap rounded-md border border-border bg-popover px-2 py-1 text-xs font-normal text-popover-foreground shadow-md group-hover:block group-focus-visible:block";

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
            "hidden shrink-0 flex-col overflow-hidden border-r border-border bg-card transition-[width]",
            breakpoint === "lg" ? "lg:flex" : "md:flex",
            rails,
        )}
    >
        <div
            class={cn(
                "flex flex-col gap-3",
                collapsed ? "items-center p-3" : "p-4",
                collapsed && "[&_[data-rail-text]]:hidden",
            )}
        >
            {@render brand()}
            {#if railActions}
                <div
                    class={cn(
                        "w-full",
                        collapsed && "[&_[data-rail-text]]:hidden",
                    )}
                >
                    {@render railActions()}
                </div>
            {/if}
        </div>

        <div
            class="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto px-3 pb-3"
        >
            <nav
                class={cn("flex flex-col gap-1", collapsed && "items-center")}
                aria-label={label}
            >
                {#each shownItems as item (item.href)}
                    {@const active = item.active}
                    <a
                        href={item.href}
                        aria-current={active ? "page" : undefined}
                        aria-label={collapsed ? item.label : undefined}
                        class={cn(
                            "group relative flex min-h-10 min-w-0 items-center gap-3 rounded-lg px-3 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                            collapsed && "justify-center px-0",
                            active
                                ? "bg-primary/10 text-primary"
                                : "text-muted-foreground hover:bg-accent hover:text-foreground",
                        )}
                    >
                        <item.icon class="size-4 shrink-0" aria-hidden="true" />
                        {#if collapsed}
                            <span class={tooltip}>{item.label}</span>
                        {:else}
                            <span class="truncate">{item.label}</span>
                        {/if}
                    </a>
                {/each}
            </nav>
            {#if railSection}{@render railSection()}{/if}
        </div>

        <div class="flex flex-col">
            {#if footer}
                <div
                    class={cn(
                        "border-t border-border",
                        collapsed && "[&_[data-rail-text]]:hidden",
                    )}
                >
                    {@render footer()}
                </div>
            {/if}
            <div class="border-t border-border p-2">
                <button
                    type="button"
                    class={cn(
                        "group relative flex min-h-10 w-full items-center rounded-lg text-sm font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                        collapsed ? "justify-center" : "gap-3 px-3",
                    )}
                    aria-expanded={!collapsed}
                    aria-label={collapsed ? "Open sidebar" : "Collapse sidebar"}
                    onclick={toggle}
                >
                    {#if collapsed}
                        <ChevronRight
                            class="size-4 shrink-0"
                            aria-hidden="true"
                        />
                        <span class={tooltip}>Open sidebar</span>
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
            class={cn("min-h-0 flex-1 overflow-y-auto", mainClass)}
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
                {#each shownItems as item (item.href)}
                    {@const active = item.active}
                    <a
                        href={item.href}
                        aria-current={active ? "page" : undefined}
                        class={cn(
                            "flex min-h-12 flex-col items-center justify-center gap-1 rounded-lg px-1 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
                            active
                                ? "bg-primary/10 text-primary"
                                : "text-muted-foreground hover:bg-accent hover:text-foreground",
                        )}
                    >
                        <item.icon class="size-5 shrink-0" aria-hidden="true" />
                        <span class="truncate">
                            {item.mobileLabel ?? item.label}
                        </span>
                    </a>
                {/each}
            </nav>
        {/if}
    </div>
</div>
