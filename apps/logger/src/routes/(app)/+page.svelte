<script lang="ts">
import EllipsisVertical from "@lucide/svelte/icons/ellipsis-vertical";
import Notebook from "@lucide/svelte/icons/notebook";
import Plus from "@lucide/svelte/icons/plus";
import { Alert, Button, ConfirmDialog, Dialog, FormField, Input, Page, PageHeader } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import type { Log } from "$lib/domain";
import { createLogDialog } from "$lib/state/create-log-dialog.svelte";
import { loggerState } from "$lib/state/logger.svelte";

const recordFormatter = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  year: "numeric",
});

function statsFor(log: Log) {
  return loggerState.logStats.get(log.id) ?? { entries: 0, summaries: 0, lastEntryAt: null };
}

function recordSummary(log: Log): string {
  const stats = statsFor(log);
  const entries = stats.entries;
  if (entries === 0) return "No entries yet";
  const entriesLabel = `${entries} ${entries === 1 ? "entry" : "entries"}`;
  if (!stats.lastEntryAt) return entriesLabel;
  return `${entriesLabel} · Last entry ${recordFormatter.format(new Date(stats.lastEntryAt))}`;
}

let menuFor = $state<string | undefined>(undefined);
let menuTrigger: HTMLButtonElement | undefined;

function handleKeydown(event: KeyboardEvent) {
  if (event.key === "Escape" && menuFor) {
    event.preventDefault();
    menuFor = undefined;
    menuTrigger?.focus();
  }
}

let renaming = $state<Log | undefined>(undefined);
let renameValue = $state("");
let renameBusy = $state(false);
let renameError = $state("");

let deleting = $state<Log | undefined>(undefined);
let deletingOpen = $state(false);
let deleteBusy = $state(false);
let deleteError = $state("");

const deletingStats = $derived(deleting ? statsFor(deleting) : undefined);

function openRename(log: Log) {
  menuFor = undefined;
  renameValue = log.name;
  renameError = "";
  renaming = log;
}

async function submitRename() {
  if (!renaming || renameBusy) return;
  const name = renameValue.trim();
  if (!name) {
    renameError = "Enter a name for this log.";
    return;
  }
  if (name === renaming.name) {
    renaming = undefined;
    return;
  }
  renameBusy = true;
  renameError = "";
  try {
    await loggerState.renameLog(renaming.id, name);
    renaming = undefined;
  } catch (cause) {
    renameError = cause instanceof Error ? cause.message : "Could not rename this log. Try again.";
  } finally {
    renameBusy = false;
  }
}

function openDelete(log: Log) {
  menuTrigger?.focus();
  menuFor = undefined;
  deleteError = "";
  deleting = log;
  deletingOpen = true;
}

async function confirmDelete() {
  if (!deleting || deleteBusy) return;
  deleteBusy = true;
  deleteError = "";
  try {
    await loggerState.deleteLog(deleting.id);
    deleting = undefined;
  } catch (cause) {
    deleteError = cause instanceof Error ? cause.message : "Could not delete this log. Try again.";
  } finally {
    deleteBusy = false;
  }
}
</script>

<svelte:head><title>Your Logs | Logger</title></svelte:head>
<svelte:document onkeydown={handleKeydown} />

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
  <PageHeader title="Your Logs" description="Keep track of daily life. Everything works offline.">
    {#snippet actions()}
      <Button variant="default" size="md" type="button" onclick={() => createLogDialog.show()}>
        <Plus class="size-4" aria-hidden="true" />
        Create Log
      </Button>
    {/snippet}
  </PageHeader>

  {#if !application.isAuthenticated && application.workspaceAccount && !application.usesDevices}
    <p class="text-xs text-muted-foreground">
      Showing local data for <span class="font-medium text-foreground">{application.workspaceAccount.label}</span>. Manage accounts in <a class="underline underline-offset-4 hover:text-foreground" href={resolve("/settings")}>Settings</a>.
    </p>
  {/if}

  {#if loggerState.error}
    <Alert tone="danger">{loggerState.error} Reload Logger to try again.</Alert>
  {/if}

  {#if loggerState.pendingImageCleanup > 0}
    <Alert tone="warning">
      Removing image content for {loggerState.pendingImageCleanup} removed
      {loggerState.pendingImageCleanup === 1 ? "image" : "images"}. {loggerState.imageCleanupError ?? "Logger will retry when it opens again."}
      <button type="button" class="underline" onclick={() => void loggerState.retryImageCleanup()}>
        Try again
      </button>
    </Alert>
  {/if}

  {#if !loggerState.ready}
    <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading your logs…</p>
  {:else if loggerState.logs.length === 0}
    <section class="flex flex-col items-center rounded-2xl border border-dashed bg-card px-6 py-16 text-center">
      <span class="flex size-14 items-center justify-center rounded-2xl bg-primary/10 text-primary">
        <Notebook class="size-7" aria-hidden="true" />
      </span>
      <h2 class="mt-5 text-xl font-semibold tracking-tight text-balance">Start Your First Log</h2>
      <p class="mt-2 max-w-md text-sm leading-6 text-muted-foreground text-pretty">
        Choose a ready-made template for diaries, meals, walks, and more. You can also build a custom log.
      </p>
      <Button variant="default" size="md" class="mt-6" type="button" onclick={() => createLogDialog.show()}>
        <Plus class="size-4" aria-hidden="true" />
        Create Your First Log
      </Button>
      <p class="mt-4 text-xs text-muted-foreground">
        {#if application.isAuthenticated && application.activeAccountLabel}
          Signed in as {application.activeAccountLabel}.
        {:else if !application.isAuthenticated && application.workspaceAccount}
          Local workspace for {application.workspaceAccount.label}.
        {:else}
          No account needed. Your data stays on this device.
        {/if}
      </p>
    </section>
  {:else}
    <ul class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
      {#each loggerState.logs as log (log.id)}
        <li class="relative">
          <a class="flex h-full min-h-36 flex-col rounded-xl border bg-card p-5 pr-12 shadow-sm transition-colors hover:border-primary/40 hover:bg-primary/5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve(`/logs/${log.id}`)}>
            <span class="flex size-10 items-center justify-center rounded-lg bg-primary/10 text-primary">
              <Notebook class="size-5" aria-hidden="true" />
            </span>
            <span class="mt-4 break-words text-base font-semibold">{log.name}</span>
            <span class="mt-1 text-xs text-muted-foreground">{recordSummary(log)}</span>
          </a>
          <div class="absolute right-3 top-3">
            <button
              type="button"
              class="flex size-9 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              aria-expanded={menuFor === log.id}
              aria-label={`Actions for ${log.name}`}
              onclick={(event) => { menuTrigger = event.currentTarget; menuFor = menuFor === log.id ? undefined : log.id; }}
            >
              <EllipsisVertical class="size-5" aria-hidden="true" />
            </button>
            {#if menuFor === log.id}
              <button type="button" class="fixed inset-0 z-10 cursor-default" aria-hidden="true" tabindex="-1" onclick={() => { menuFor = undefined; }}></button>
              <fieldset aria-label={`Actions for ${log.name}`} class="absolute right-0 z-20 mt-1 w-40 overflow-hidden rounded-lg border bg-popover p-1 shadow-lg">
                <button type="button" class="flex w-full items-center rounded-md px-3 py-2 text-left text-sm hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" onclick={() => openRename(log)}>Rename</button>
                <button type="button" class="flex w-full items-center rounded-md px-3 py-2 text-left text-sm text-destructive hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" onclick={() => openDelete(log)}>Delete</button>
              </fieldset>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
  </div>

  <Dialog open={renaming !== undefined} onclose={() => { renaming = undefined; }} title="Rename Log" description="Give this log a new name." class="max-w-md">
    {#if renaming}
      <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void submitRename(); }}>
        {#if renameError}<Alert tone="danger">{renameError}</Alert>{/if}
        <FormField id="rename-log" label="Name" required>
          {#snippet children(control)}
            <Input {...control} name="rename-log" autocomplete="off" bind:value={renameValue} type="text" required disabled={renameBusy} />
          {/snippet}
        </FormField>
        <div class="flex flex-wrap justify-end gap-2">
          <Button variant="secondary" size="md" type="button" disabled={renameBusy} onclick={() => { renaming = undefined; }}>Cancel</Button>
          <Button variant="default" size="md" type="submit" disabled={renameBusy}>{renameBusy ? "Saving…" : "Save"}</Button>
        </div>
      </form>
    {/if}
  </Dialog>

  <ConfirmDialog
    bind:open={deletingOpen}
    onclose={() => { deleting = undefined; }}
    title="Delete this log?"
    description={deleting ? `“${deleting.name}” and its records` : undefined}
    confirmLabel="Delete log"
    busy={deleteBusy}
    onconfirm={() => void confirmDelete()}
  >
    {#snippet details()}
      <p class="text-sm text-muted-foreground">
        {#if deletingStats}
          This removes the log and its {deletingStats.entries} {deletingStats.entries === 1 ? "entry" : "entries"}, {deletingStats.summaries} {deletingStats.summaries === 1 ? "summary" : "summaries"}, and their images. This cannot be undone.
        {/if}
      </p>
      {#if deleteError}<Alert tone="danger">{deleteError}</Alert>{/if}
    {/snippet}
  </ConfirmDialog>
</Page>
