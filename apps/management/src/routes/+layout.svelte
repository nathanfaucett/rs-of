<script lang="ts" module>
    import "@ofsdk/ui/theme.css";
</script>

<script lang="ts">
    import IdCard from "@lucide/svelte/icons/id-card";
    import Settings from "@lucide/svelte/icons/settings";
    import { getTheme } from "@ofsdk/svelte-headless";
    import { Notifications } from "@ofsdk/ui";
    import { onMount } from "svelte";
    import { resolve } from "$app/paths";
    import { page } from "$app/state";
    import type { RouteId } from "$app/types";
    import favicon from "$lib/assets/favicon.svg";
    import SettingsDialog from "$lib/common/components/SettingsDialog.svelte";
    import { createdClients } from "$lib/common/state/createdClients.svelte";
    import { notifications } from "$lib/common/state/notifications.svelte";
    import { settingsDialog } from "$lib/common/state/settingsDialog.svelte";
    import { handleDeepLink } from "$lib/common/util/handleDeepLink";
    import { isManagementHost } from "$lib/common/util/managementHost";
    import type { LayoutProps } from "./$types";

    const routeTitles: Partial<Record<RouteId, string>> = {
        "/(auth)": "Dashboard",
        "/(auth)/applications": "Applications",
        "/(auth)/applications/[applicationId]": "Application details",
        "/(auth)/authorize": "Authorize",
        "/(auth)/clients": "Clients",
        "/(auth)/clients/[clientId]": "Client details",
        "/(auth)/devices": "Devices",
        "/(auth)/register": "Register Client",
        "/(auth)/roles": "Roles",
        "/(auth)/storage": "Storage",
        "/(auth)/users": "Users",
        "/(auth)/users/[userId]": "User details",
        "/callback": "Complete sign-in",
        "/config": "Settings",
        "/logout": "Sign out",
        "/maintenance": "Local Node maintenance",
        "/native-callback": "Complete native sign-in",
        "/policy": "Privacy policy",
        "/setup": "Node setup",
        "/setup/installation": "Installation setup",
        "/setup/join": "Join Installation",
        "/signin": "Sign in",
        "/terms": "Terms of service",
    };
    const title = $derived(page.route.id && routeTitles[page.route.id]);
    const settings = $derived(page.route.id === "/config");

    let { children }: LayoutProps = $props();

    function onSessionStorage({ key, storageArea }: StorageEvent) {
        if (
            storageArea === localStorage &&
            (key === null ||
                (key.startsWith("oidc.token:") && key.endsWith(":response")))
        ) {
            createdClients.clear();
        }
    }

    $effect(() => {
        if (getTheme() === "dark") {
            document.documentElement.classList.add("dark");
            return;
        }

        document.documentElement.classList.remove("dark");
    });

    onMount(() => {
        if (!isManagementHost()) {
            return;
        }

        let onOpenUrlUnlistenFn: (() => void) | undefined;

        import("@tauri-apps/plugin-deep-link").then(({ onOpenUrl }) =>
            onOpenUrl(handleDeepLink).then((unlisten) => {
                onOpenUrlUnlistenFn = unlisten;
            }),
        );

        return () => {
            onOpenUrlUnlistenFn?.();
        };
    });
</script>

<svelte:window onstorage={onSessionStorage} />

<svelte:head>
    {#if title && !page.error}
        <title>{title} — Management</title>
    {/if}
    <link rel="icon" href={favicon} />
    <link
        rel="manifest"
        crossorigin="use-credentials"
        href={resolve("/manifest.json")}
    />
</svelte:head>

{#if page.error || !page.route.id?.startsWith("/(auth)")}
    <a
        href="#main-content"
        class="sr-only z-50 rounded-lg bg-card p-3 focus:not-sr-only focus:absolute focus:top-2 focus:left-2"
    >
        Skip to main content
    </a>
    <header class="shrink-0 border-b border-border bg-card">
        <div
            class="mx-auto flex w-full max-w-6xl items-center justify-between gap-3 px-4 py-2 sm:px-6"
        >
            <a
                href={resolve("/")}
                class="flex items-center gap-2.5 text-sm font-semibold no-underline"
            >
                <span
                    class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground"
                >
                    <IdCard size={20} aria-hidden="true" />
                </span>
                OF Management
            </a>
            <button
                type="button"
                aria-current={settings ? "page" : undefined}
                class={[
                    "flex min-h-11 cursor-pointer items-center gap-2 rounded-lg px-3 text-sm font-medium",
                    settings
                        ? "bg-accent text-accent-foreground"
                        : "text-muted-foreground hover:bg-accent hover:text-foreground",
                ]}
                onclick={() => settingsDialog.show()}
            >
                <Settings size={17} aria-hidden="true" />
                Settings
            </button>
        </div>
    </header>
    <main
        id="main-content"
        tabindex="-1"
        class="min-h-0 flex-1 overflow-auto py-6 wrap-anywhere focus-visible:-outline-offset-2 sm:py-10"
    >
        {@render children()}
    </main>
{:else}
    {@render children()}
{/if}

<SettingsDialog />
<Notifications {notifications} />
