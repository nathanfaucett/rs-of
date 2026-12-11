<script lang="ts">
    import Settings from "@lucide/svelte/icons/settings";
    import { Button, buttonVariants, Dialog } from "@ofsdk/ui";
    import { isTauri } from "@tauri-apps/api/core";
    import { resolve } from "$app/paths";
    import ConfigForm from "$lib/common/components/ConfigForm.svelte";
    import { m } from "$lib/paraglide/messages";

    interface Props {
        floating?: boolean;
        collapsed?: boolean;
    }

    let { floating = false, collapsed = false }: Props = $props();
    let configForm = $state<ConfigForm>();
    let configModal = $state<Dialog>();

    function showConfig() {
        configForm?.reset();
        configModal?.show();
    }
</script>

<Button
    type="button"
    variant={floating ? "secondary" : undefined}
    class={floating
        ? "fixed right-4 bottom-4 z-40 size-11 rounded-full p-0 shadow-lg"
        : [
              "flex w-full cursor-pointer items-center gap-3 rounded-md px-3 py-2 text-sm font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground",
              collapsed && "lg:justify-center lg:px-0",
          ]}
    aria-label={m.env_config()}
    title={m.env_config()}
    onclick={showConfig}
>
    <Settings size={18} class="shrink-0" aria-hidden="true" />
    {#if !floating}
        <span class={collapsed ? "lg:hidden" : undefined}>
            {m.env_config()}
        </span>
    {/if}
</Button>

<Dialog bind:this={configModal} title={m.env_config()}>
    <ConfigForm bind:this={configForm} onSaved={() => configModal?.close()} />
    {#if isTauri()}
        <a
            class={buttonVariants({ variant: "secondary", size: "md" })}
            href={resolve("/maintenance")}
            onclick={() => configModal?.close()}
        >
            Local Node maintenance
        </a>
    {/if}
</Dialog>
