<script lang="ts">
    import IdCard from "@lucide/svelte/icons/id-card";
    import LogOut from "@lucide/svelte/icons/log-out";
    import Settings from "@lucide/svelte/icons/settings";
    import { Sidebar } from "@ofsdk/ui";
    import { goto } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";
    import { dashboard, managementSections } from "$lib/common/navigation";
    import { clearOidcSession } from "$lib/common/state/oidc.svelte";
    import { settingsDialog } from "$lib/common/state/settingsDialog.svelte";
    import type { LayoutProps } from "./$types";

    let { children }: LayoutProps = $props();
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
        <span data-rail-text class="truncate">OF Management</span>
    </a>
{/snippet}

{#snippet footer()}
    <div class="flex flex-col gap-1 border-t border-border p-3">
        <button
            type="button"
            class="flex min-h-11 items-center gap-3 rounded-lg px-3 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground"
            onclick={() => settingsDialog.show()}
        >
            <Settings size={18} aria-hidden="true" />
            <span data-rail-text>Settings</span>
        </button>
        <button
            type="button"
            class="flex min-h-11 items-center gap-3 rounded-lg px-3 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground"
            onclick={() => void onSignOut()}
        >
            <LogOut size={18} aria-hidden="true" />
            <span data-rail-text>Sign out</span>
        </button>
    </div>
{/snippet}

{#snippet headerActions()}
    <button
        type="button"
        aria-label="Settings"
        title="Settings"
        class="flex min-h-11 items-center justify-center rounded-lg px-3 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground"
        onclick={() => settingsDialog.show()}
    >
        <Settings size={18} aria-hidden="true" />
    </button>
    <button
        type="button"
        aria-label="Sign out"
        title="Sign out"
        class="flex min-h-11 items-center justify-center rounded-lg px-3 text-sm font-medium text-muted-foreground hover:bg-accent hover:text-foreground"
        onclick={() => void onSignOut()}
    >
        <LogOut size={18} aria-hidden="true" />
    </button>
{/snippet}

<Sidebar
    label="Management"
    collapsedKey="management:sidebar-collapsed"
    breakpoint="md"
    mainClass="@container/management wrap-anywhere py-5 focus-visible:-outline-offset-2 sm:py-8"
    {brand}
    {footer}
    {headerActions}
    items={links.map((link) => ({
        href: resolve(link.path),
        label: link.label,
        mobileLabel: link.mobileLabel,
        icon: link.icon,
        active: current?.path === link.path,
    }))}
>
    {@render children()}
</Sidebar>
