<script lang="ts">
import LayoutList from "@lucide/svelte/icons/layout-list";
import Notebook from "@lucide/svelte/icons/notebook";
import Plus from "@lucide/svelte/icons/plus";
import Settings from "@lucide/svelte/icons/settings";
import { buttonVariants, cn } from "@ofsdk/ui";
import { onMount, type Snippet } from "svelte";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { addEntry } from "$lib/state/add-entry.svelte";
import { createLogDialog } from "$lib/state/create-log-dialog.svelte";
import { loggerState } from "$lib/state/logger.svelte";
import CreateLogDialog from "./CreateLogDialog.svelte";
import SyncStatus from "./SyncStatus.svelte";

let { children }: { children: Snippet } = $props();

onMount(() => {
  void loggerState.start().catch(() => {});
});

const onHome = $derived(page.url.pathname === resolve("/"));
const onSettings = $derived(page.url.pathname === resolve("/settings"));
const logsPrefix = resolve("/logs/");
/** The Log history, not its settings page: only there does the bar add an Entry. */
const onLogHistory = $derived(
  page.url.pathname.startsWith(logsPrefix) &&
    !page.url.pathname.slice(logsPrefix.length).includes("/")
);
const logId = $derived(page.params.id);

function navClass(active: boolean, mobile = false) {
  return cn(
    "flex items-center justify-center gap-2 rounded-lg text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
    mobile ? "min-h-12 flex-col gap-1 text-xs" : "min-h-10 justify-start px-3",
    active ? "bg-primary/10 text-primary" : "text-muted-foreground hover:bg-accent hover:text-foreground"
  );
}
</script>

<a class="fixed left-4 top-4 z-50 -translate-y-24 rounded-md bg-primary px-4 py-2 text-primary-foreground transition-transform focus:translate-y-0" href="#main-content">
  Skip to content
</a>

<div class="flex h-dvh min-h-0 w-full bg-background text-foreground md:flex-row">
  <aside class="hidden w-64 shrink-0 flex-col border-r border-border bg-card md:flex">
    <div class="p-4">
      <a class="flex items-center gap-3 rounded-lg px-2 py-2 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve("/")}>
        <span class="flex size-10 items-center justify-center rounded-xl bg-primary text-primary-foreground">
          <Notebook class="size-5" aria-hidden="true" />
        </span>
        <span>
          <span class="block text-lg font-semibold tracking-tight">Logger</span>
          <span class="block text-xs text-muted-foreground">Your personal record</span>
        </span>
      </a>
      <button class={buttonVariants({ variant: "primary", class: "mt-5 w-full" })} type="button" onclick={() => createLogDialog.show()}>
        <Plus class="size-4" aria-hidden="true" />
        New Log
      </button>
    </div>

    <div class="min-h-0 flex-1 overflow-y-auto px-4 pb-4">
      <nav class="flex flex-col gap-1" aria-label="Primary">
        <a class={navClass(onHome)} href={resolve("/")} aria-current={onHome ? "page" : undefined}>
          <LayoutList class="size-4" aria-hidden="true" />
          All Logs
        </a>
        <a class={navClass(onSettings)} href={resolve("/settings")} aria-current={onSettings ? "page" : undefined}>
          <Settings class="size-4" aria-hidden="true" />
          Settings
        </a>
      </nav>

      {#if loggerState.logs.length > 0}
        <div class="mt-7">
          <p class="px-3 text-xs font-semibold uppercase tracking-wider text-muted-foreground">Your Logs</p>
          <nav class="mt-2 flex flex-col gap-1" aria-label="Your logs">
            {#each loggerState.logs as log (log.id)}
              {@const active = page.params.id === log.id}
              <a class={cn(navClass(active), "min-w-0")} href={resolve(`/logs/${log.id}`)} aria-current={active ? "page" : undefined}>
                <Notebook class="size-4 shrink-0" aria-hidden="true" />
                <span class="truncate">{log.name}</span>
              </a>
            {/each}
          </nav>
        </div>
      {/if}
    </div>

    <div class="border-t border-border px-4 py-3">
      <SyncStatus compact />
    </div>
  </aside>

  <div class="flex min-h-0 min-w-0 flex-1 flex-col">
    <header class="flex h-16 shrink-0 items-center justify-between border-b border-border bg-card px-4 md:hidden">
      <a class="flex items-center gap-2 rounded-md font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve("/")}>
        <span class="flex size-8 items-center justify-center rounded-lg bg-primary text-primary-foreground">
          <Notebook class="size-4" aria-hidden="true" />
        </span>
        Logger
      </a>
      <SyncStatus compact />
    </header>

    <main id="main-content" class="min-h-0 flex-1 overflow-y-auto overscroll-behavior-contain p-3 sm:p-5 lg:p-6" tabindex="-1">
      {@render children()}
    </main>

    <nav class="grid shrink-0 grid-cols-3 border-t border-border bg-card px-2 pb-[env(safe-area-inset-bottom)] md:hidden" aria-label="Primary">
      <a class={navClass(onHome, true)} href={resolve("/")} aria-current={onHome ? "page" : undefined}>
        <LayoutList class="size-5" aria-hidden="true" />
        Logs
      </a>
      {#if onLogHistory && logId}
        <button class={navClass(false, true)} type="button" onclick={() => addEntry.show(logId)}>
          <Plus class="size-5" aria-hidden="true" />
          Add Entry
        </button>
      {:else}
        <button class={navClass(false, true)} type="button" onclick={() => createLogDialog.show()}>
          <Plus class="size-5" aria-hidden="true" />
          New Log
        </button>
      {/if}
      <a class={navClass(onSettings, true)} href={resolve("/settings")} aria-current={onSettings ? "page" : undefined}>
        <Settings class="size-5" aria-hidden="true" />
        Settings
      </a>
    </nav>
  </div>
</div>

<CreateLogDialog bind:open={createLogDialog.open} />
