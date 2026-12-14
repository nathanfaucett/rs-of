<script lang="ts">
    import IdCard from "@lucide/svelte/icons/id-card";
    import LogOut from "@lucide/svelte/icons/log-out";
    import Settings from "@lucide/svelte/icons/settings";
    import { afterNavigate, goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";
    import { dashboard, managementSections } from "$lib/common/navigation";
    import { clearOidcSession } from "$lib/common/state/oidc.svelte";
    import type { LayoutProps } from "./$types";

    let { children }: LayoutProps = $props();
    let main = $state<HTMLElement>();
    const links = [dashboard, ...managementSections];
    const current = $derived(
        links.find(({ path }) => {
            const route = page.route.id?.replace(/^\/\(auth\)/, "") || "/";
            const section = /^\/(clients|roles|register)(\/|$)/.test(route)
                ? "/applications"
                : route;
            return (
                section === path ||
                (path !== "/" && section.startsWith(`${path}/`))
            );
        }),
    );

    afterNavigate(({ from, to }) => {
        const previous = from?.url?.pathname;
        const next = to?.url?.pathname;
        if (previous && next && previous !== next) {
            main?.scrollTo(0, 0);
            main?.focus({ preventScroll: true });
        }
    });

    async function onSignOut() {
        clearOidcSession();
        await goto(resolve("/signin"));
    }
</script>

{#snippet brand()}
    <a
        href={resolve("/")}
        class="flex min-w-0 items-center gap-2.5 text-sm font-semibold no-underline"
    >
        <span
            class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground"
        >
            <IdCard size={20} aria-hidden="true" />
        </span>
        <span class="truncate">OF Management</span>
    </a>
{/snippet}

{#snippet accountActions(mobile: boolean)}
    <a
        href={resolve("/config")}
        aria-label="Settings"
        title="Settings"
        class={[
            "flex min-h-11 items-center gap-3 rounded-lg text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground",
            mobile ? "justify-center px-3" : "px-3",
        ]}
    >
        <Settings size={18} aria-hidden="true" />
        {#if !mobile}Settings{/if}
    </a>
    <button
        type="button"
        onclick={onSignOut}
        aria-label="Sign out"
        title="Sign out"
        class={[
            "flex min-h-11 cursor-pointer items-center gap-3 rounded-lg px-3 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground",
            mobile ? "justify-center" : "w-full",
        ]}
    >
        <LogOut size={18} aria-hidden="true" />
        {#if !mobile}Sign out{/if}
    </button>
{/snippet}

<div class="flex min-h-0 w-full flex-1 flex-col md:flex-row">
    <header
        class="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-card px-4 py-2 md:hidden"
    >
        {@render brand()}
        <div class="flex shrink-0">{@render accountActions(true)}</div>
    </header>

    <div
        class="order-last shrink-0 border-t border-border bg-card pb-[env(safe-area-inset-bottom)] md:order-0 md:flex md:w-56 md:flex-col md:overflow-y-auto md:border-t-0 md:border-r md:pb-0"
    >
        <div class="hidden px-4 py-5 md:block">{@render brand()}</div>
        <nav
            aria-label="Management"
            class="grid grid-cols-5 gap-1 px-1 py-1 md:flex md:flex-1 md:flex-col md:px-3 md:py-2"
        >
            {#each links as link (link.path)}
                {@const active = current?.path === link.path}
                <a
                    href={resolve(link.path)}
                    aria-current={active ? "page" : undefined}
                    aria-label={link.label}
                    class={[
                        "flex min-h-12 min-w-0 flex-col items-center justify-center gap-1 rounded-lg px-0.5 py-1.5 text-[0.6875rem] font-medium no-underline md:min-h-11 md:flex-row md:justify-start md:gap-3 md:px-3 md:text-sm",
                        active
                            ? "bg-accent font-semibold text-accent-foreground"
                            : "text-muted-foreground hover:bg-accent hover:text-foreground",
                    ]}
                >
                    <link.icon size={18} class="shrink-0" aria-hidden="true" />
                    <span>
                        <span class="md:hidden">
                            {link.mobileLabel ?? link.label}
                        </span>
                        <span class="hidden md:inline">{link.label}</span>
                    </span>
                </a>
            {/each}
        </nav>
        <div class="hidden border-t border-border p-3 md:block">
            {@render accountActions(false)}
        </div>
    </div>

    <main
        id="main-content"
        bind:this={main}
        tabindex="-1"
        class="@container/management min-h-0 min-w-0 flex-1 overflow-auto py-5 wrap-anywhere focus-visible:-outline-offset-2 sm:py-8"
    >
        {@render children()}
    </main>
</div>
