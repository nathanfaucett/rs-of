<script lang="ts">
import CalendarPlus from "@lucide/svelte/icons/calendar-plus";
import Check from "@lucide/svelte/icons/check";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import MessageSquare from "@lucide/svelte/icons/message-square";
import Pencil from "@lucide/svelte/icons/pencil";
import Plus from "@lucide/svelte/icons/plus";
import Settings from "@lucide/svelte/icons/settings";
import Trash2 from "@lucide/svelte/icons/trash-2";
import X from "@lucide/svelte/icons/x";
import { Alert, Button, buttonVariants, Card, FormField, Input, Page, PageHeader, Select, Textarea } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import {
  type Entry,
  type EntryValue,
  type Field as FieldDef,
  formatInstant,
  type Grouping,
  type HistoryItem,
  type Summary,
  unitLabel,
} from "$lib/domain";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import { LogController } from "$lib/state/logger.svelte";
import AttachmentImage from "$lib/ui/AttachmentImage.svelte";
import { instantToLocalInput, localInputToInstant } from "$lib/ui/datetime";

let controller = $state<LogController | undefined>(undefined);

function mustLog() {
  const log = controller?.log;
  if (!log) throw new Error("Log is not loaded.");
  return log;
}

function readAttachment(id: string) {
  if (!controller) return Promise.resolve(undefined);
  return controller.readAttachment(id);
}

$effect(() => {
  const id = page.params.id ?? "";
  const next = new LogController(id);
  controller = next;
  void next.start();
  return () => next.stop();
});

const groupingOptions: { value: Grouping; label: string }[] = [
  { value: "none", label: "No grouping" },
  { value: "day", label: "By day" },
  { value: "week", label: "By week" },
  { value: "month", label: "By month" },
];

function onGroupingChange(event: Event) {
  if (!controller?.log) return;
  const value = (event.currentTarget as HTMLSelectElement).value as Grouping;
  controller.groupingOverride = value === controller.log.history.grouping ? undefined : value;
}

let confirmingDelete = $state<string | undefined>(undefined);
let confirmingSummaryDelete = $state<string | undefined>(undefined);
let actionError = $state("");
/** Item ids whose long text is open; a grouped item keeps its text behind one note icon. */
let openText = $state<string[]>([]);

function toggleText(id: string) {
  openText = openText.includes(id) ? openText.filter((entry) => entry !== id) : [...openText, id];
}

async function deleteEntry(entryId: string) {
  if (!controller) return;
  actionError = "";
  try {
    await controller.deleteEntry(entryId);
    confirmingDelete = undefined;
  } catch (cause) {
    actionError = cause instanceof Error ? cause.message : "Could not delete this entry. Try again.";
  }
}

async function deleteSummary(summaryId: string) {
  if (!controller) return;
  actionError = "";
  try {
    await controller.deleteSummary(summaryId);
    confirmingSummaryDelete = undefined;
  } catch (cause) {
    actionError = cause instanceof Error ? cause.message : "Could not delete this summary. Try again.";
  }
}

let summaryOccurred = $state("");
let summaryText = $state("");
let summaryError = $state("");
let showSummaryForm = $state(false);
let summaryBusy = $state(false);
let editingSummary = $state.raw<Summary | undefined>(undefined);

function openSummaryForm(summary?: Summary) {
  editingSummary = summary;
  summaryOccurred = instantToLocalInput(mustLog().timeZone, summary?.occurredAt ?? new Date().toISOString());
  summaryText = summary?.text ?? "";
  summaryError = "";
  showSummaryForm = true;
}

async function saveSummary() {
  if (!controller?.log || summaryBusy) return;
  summaryError = "";
  const { timeZone } = controller.log;
  const occurredAt = editingSummary && summaryOccurred === instantToLocalInput(timeZone, editingSummary.occurredAt)
    ? editingSummary.occurredAt
    : localInputToInstant(timeZone, summaryOccurred);
  if (!occurredAt) {
    summaryError = "Enter a valid date and time.";
    return;
  }
  summaryBusy = true;
  try {
    const draft = { occurredAt, text: summaryText };
    if (editingSummary) await controller.updateSummary(editingSummary.id, draft);
    else await controller.createSummary(draft);
    showSummaryForm = false;
  } catch (cause) {
    summaryError = cause instanceof Error ? cause.message : "Could not save this summary. Try again.";
  } finally {
    summaryBusy = false;
  }
}

function optionLabel(field: FieldDef, optionId: string): string {
  if (field.config.kind !== "singleSelect" && field.config.kind !== "multiSelect") return optionId;
  return field.config.options.find((option) => option.id === optionId)?.label ?? optionId;
}

/** Effective grouping after a temporary override; it decides the card boundary. */
const effectiveGrouping = $derived(
  controller?.groupingOverride ?? controller?.history?.log.history.grouping
);
/** Day grouping presents one card per day; other groupings keep a card per Entry. */
const dayGrouped = $derived(effectiveGrouping === "day");
/** Every grouping keeps a card per Entry; only "No grouping" lists one chronological list. */
const grouped = $derived(effectiveGrouping !== "none");
const fields = $derived(controller?.fields ?? []);

/** Free text is the only value a grouped item collapses; images and choices stay visible. */
function isTextValue(value: EntryValue | undefined): boolean {
  return value?.kind === "shortText" || value?.kind === "multilineText";
}

function hasTextField(entry: Entry): boolean {
  return fields.some((field) => isTextValue(entry.values[field.id]));
}

function renderValue(field: FieldDef | undefined, value: EntryValue | undefined): string {
  if (!value) return "";
  switch (value.kind) {
    case "shortText":
    case "multilineText":
      return value.text;
    case "number":
      return `${value.amount}${field ? ` ${unitLabel(field, value.unitId) ?? ""}` : ""}`.trim();
    case "boolean":
      return value.value ? "Yes" : "No";
    case "singleSelect":
      return field ? optionLabel(field, value.optionId) : value.optionId;
    case "multiSelect":
      return value.optionIds.map((id) => (field ? optionLabel(field, id) : id)).join(", ");
    case "date":
      return value.date;
    case "time":
      return value.time;
    case "dateTime":
      return value.instant;
    case "image":
      return "";
  }
}
</script>

<svelte:head><title>{controller?.log?.name ?? "Log"} | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
    {#if controller?.error}
      <Alert tone="danger">{controller.error} Reload the page to try again.</Alert>
    {:else if controller?.history}
      {@const log = mustLog()}
      {@const nextReminder = reminderService.nextByLogId[log.id]}
      <nav class="flex items-center gap-1 text-sm text-muted-foreground" aria-label="Breadcrumb">
        <a class="rounded-sm transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve("/")}>Logs</a>
        <ChevronRight class="size-4" aria-hidden="true" />
        <span class="truncate" aria-current="page">{log.name}</span>
      </nav>
      <PageHeader
        title={log.name}
        description={log.schedule?.enabled
          ? (nextReminder ? `Next reminder: ${formatInstant(log.timeZone, nextReminder)}` : "Reminders are on. No future occurrence is scheduled.")
          : "Your entries and summaries, newest first."}
      >
        {#snippet actions()}
          <a class={buttonVariants({ variant: "secondary" })} href={resolve(`/logs/${log.id}/settings`)}>
            <Settings class="size-4" aria-hidden="true" />
            Log Settings
          </a>
          <a class={buttonVariants({ variant: "primary" })} href={resolve(`/logs/${log.id}/entries/new`)}>
            <Plus class="size-4" aria-hidden="true" />
            Add Entry
          </a>
        {/snippet}
      </PageHeader>

      {#if actionError}<Alert tone="danger">{actionError}</Alert>{/if}

      <div class="flex flex-wrap items-end justify-between gap-3 rounded-xl border bg-card p-3 shadow-sm">
        <FormField id="grouping" label="Group History">
          {#snippet children(control)}
            <Select
              {...control}
              value={controller?.groupingOverride ?? log.history.grouping}
              onchange={onGroupingChange}
              aria-label="History grouping"
            >
              {#each groupingOptions as option (option.value)}
                <option value={option.value}>{option.label}{option.value === log.history.grouping ? " (default)" : ""}</option>
              {/each}
            </Select>
          {/snippet}
        </FormField>
        <Button variant="secondary" size="icon" type="button" disabled={showSummaryForm} aria-label="Add Summary" title="Add Summary" onclick={() => openSummaryForm()}>
          <Plus class="size-4" aria-hidden="true" />
        </Button>
      </div>

      {#snippet summaryForm()}
        <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void saveSummary(); }}>
          {#if summaryError}<Alert tone="danger">{summaryError}</Alert>{/if}
          <FormField id="summary-occurred" label="Summary Time" required>
            {#snippet children(control)}
              <Input {...control} name="summary-occurred" autocomplete="off" bind:value={summaryOccurred} type="datetime-local" required disabled={summaryBusy} />
            {/snippet}
          </FormField>
          <FormField id="summary-text" label="Summary" required>
            {#snippet children(control)}
              <Textarea {...control} name="summary" autocomplete="off" bind:value={summaryText} rows={3} required disabled={summaryBusy} />
            {/snippet}
          </FormField>
          <div class="flex flex-wrap justify-end gap-2">
            <Button variant="secondary" size="md" type="button" disabled={summaryBusy} onclick={() => { showSummaryForm = false; }}>Cancel</Button>
            <Button variant="primary" size="md" type="submit" disabled={summaryBusy}>{summaryBusy ? "Saving…" : "Save Summary"}</Button>
          </div>
        </form>
      {/snippet}

      {#if showSummaryForm && !editingSummary}
        <Card title="New Summary" description="Add a note to this point in your history.">{@render summaryForm()}</Card>
      {/if}

      {#snippet notesToggle(id: string, disabled = false)}
        {@const textOpen = openText.includes(id)}
        <Button
          variant="ghost"
          size="icon"
          type="button"
          {disabled}
          aria-label={textOpen ? "Hide notes" : "Show notes"}
          title={textOpen ? "Hide notes" : "Show notes"}
          aria-expanded={textOpen}
          onclick={() => toggleText(id)}
        >
          <MessageSquare class="size-4" aria-hidden="true" />
        </Button>
      {/snippet}

      {#snippet entryBody(entry: Entry, compact: boolean)}
        {@const textOpen = openText.includes(entry.id)}
        {@const hasText = hasTextField(entry)}
        <div class="flex flex-col gap-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <time class="text-xs font-medium text-muted-foreground" datetime={entry.occurredAt}>{formatInstant(log.timeZone, entry.occurredAt)}</time>
            <div class="flex flex-wrap items-center gap-1">
              {#if compact && hasText}
                {@render notesToggle(entry.id)}
              {/if}
              {#if confirmingDelete === entry.id}
                <span class="mr-1 text-xs text-muted-foreground">Delete this entry?</span>
                <Button variant="danger" size="icon" type="button" aria-label="Confirm Delete" title="Confirm Delete" onclick={() => void deleteEntry(entry.id)}>
                  <Check class="size-4" aria-hidden="true" />
                </Button>
                <Button variant="ghost" size="icon" type="button" aria-label="Cancel" title="Cancel" onclick={() => { confirmingDelete = undefined; }}>
                  <X class="size-4" aria-hidden="true" />
                </Button>
              {:else}
                <a
                  class={buttonVariants({ variant: "ghost", size: "icon" })}
                  href={resolve(`/logs/${log.id}/entries/${entry.id}/edit`)}
                  aria-label="Edit"
                  title="Edit"
                >
                  <Pencil class="size-4" aria-hidden="true" />
                </a>
                <Button variant="ghost" size="icon" class="text-destructive" type="button" aria-label="Delete" title="Delete" onclick={() => { confirmingDelete = entry.id; confirmingSummaryDelete = undefined; }}>
                  <Trash2 class="size-4" aria-hidden="true" />
                </Button>
              {/if}
            </div>
          </div>
          <dl class="flex flex-col gap-4">
            {#each fields as field (field.id)}
              {@const value = entry.values[field.id]}
              {#if value !== undefined && (!compact || !isTextValue(value) || textOpen)}
                <div>
                  <dt class="text-xs font-medium text-muted-foreground">{field.label}{field.archived ? " (archived)" : ""}</dt>
                  <dd class="mt-1">
                    {#if value.kind === "image"}
                      <ul class="grid grid-cols-2 gap-2 sm:grid-cols-3 md:grid-cols-4">
                        {#each value.attachmentIds as attachmentId (attachmentId)}
                          {@const attachment = controller?.attachmentsById.get(attachmentId)}
                          {#if attachment}
                            <li>
                              <AttachmentImage {attachment} {readAttachment} layout="grid" />
                              {#if attachment.caption}<p class="mt-1 truncate text-xs text-muted-foreground">{attachment.caption}</p>{/if}
                            </li>
                          {/if}
                        {/each}
                      </ul>
                    {:else}
                      <p class="whitespace-pre-wrap break-words text-sm leading-6">{renderValue(field, value)}</p>
                    {/if}
                  </dd>
                </div>
              {/if}
            {/each}
          </dl>
        </div>
      {/snippet}

      {#snippet summaryBody(summary: Summary, compact: boolean)}
        {@const textOpen = openText.includes(summary.id)}
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <p class="text-xs font-medium text-muted-foreground">Summary · {formatInstant(log.timeZone, summary.occurredAt)}</p>
            <div class="flex flex-wrap items-center gap-1">
              {#if compact}
                {@render notesToggle(summary.id, showSummaryForm)}
              {/if}
              {#if confirmingSummaryDelete === summary.id}
                <span class="mr-1 text-xs text-muted-foreground">Delete this summary?</span>
                <Button variant="danger" size="icon" type="button" disabled={showSummaryForm} aria-label="Confirm Delete" title="Confirm Delete" onclick={() => void deleteSummary(summary.id)}>
                  <Check class="size-4" aria-hidden="true" />
                </Button>
                <Button variant="ghost" size="icon" type="button" disabled={showSummaryForm} aria-label="Cancel" title="Cancel" onclick={() => { confirmingSummaryDelete = undefined; }}>
                  <X class="size-4" aria-hidden="true" />
                </Button>
              {:else}
                <Button variant="ghost" size="icon" type="button" disabled={showSummaryForm} aria-label="Edit Summary" title="Edit Summary" onclick={() => openSummaryForm(summary)}>
                  <Pencil class="size-4" aria-hidden="true" />
                </Button>
                <Button variant="ghost" size="icon" class="text-destructive" type="button" disabled={showSummaryForm} aria-label="Delete" title="Delete" onclick={() => { confirmingSummaryDelete = summary.id; confirmingDelete = undefined; }}>
                  <Trash2 class="size-4" aria-hidden="true" />
                </Button>
              {/if}
            </div>
          </div>
          {#if showSummaryForm && editingSummary?.id === summary.id}
            {@render summaryForm()}
          {:else if !compact || textOpen}
            <p class="whitespace-pre-wrap break-words text-sm leading-6">{summary.text}</p>
          {/if}
        </div>
      {/snippet}

      {#snippet historyItem(item: HistoryItem, compact: boolean)}
        {#if item.kind === "entry"}
          {@const entry = controller?.entriesById.get(item.id)}
          {#if entry}
            {#if dayGrouped}
              <article class="border-t border-border pt-4 first:border-t-0 first:pt-0">{@render entryBody(entry, compact)}</article>
            {:else}
              <Card>{@render entryBody(entry, compact)}</Card>
            {/if}
          {/if}
        {:else}
          {@const summary = controller?.summariesById.get(item.id)}
          {#if summary}
            {#if dayGrouped}
              <article class="border-t border-border pt-4 first:border-t-0 first:pt-0">{@render summaryBody(summary, compact)}</article>
            {:else}
              <Card>{@render summaryBody(summary, compact)}</Card>
            {/if}
          {/if}
        {/if}
      {/snippet}

      {#if controller.groups.length === 0}
        <section class="flex flex-col items-center rounded-2xl border border-dashed bg-card px-6 py-14 text-center">
          <span class="flex size-12 items-center justify-center rounded-xl bg-primary/10 text-primary">
            <CalendarPlus class="size-6" aria-hidden="true" />
          </span>
          <h2 class="mt-4 text-lg font-semibold">No Entries Yet</h2>
          <p class="mt-2 max-w-sm text-sm leading-6 text-muted-foreground">Add your first entry to start building this log’s history.</p>
          <a class={buttonVariants({ variant: "primary", class: "mt-5" })} href={resolve(`/logs/${log.id}/entries/new`)}>
            <Plus class="size-4" aria-hidden="true" />
            Add First Entry
          </a>
        </section>
      {:else}
        <div class="flex flex-col gap-6">
          {#each controller.groups as group (group.key)}
            {@const compact = grouped && group.items.length > 1}
            {#if dayGrouped}
              <Card title={group.label}>
                <div class="flex flex-col">
                  {#each group.items as item (item.id)}
                    {@render historyItem(item, compact)}
                  {/each}
                </div>
              </Card>
            {:else}
              <section>
                <h2 class="mb-3 text-sm font-semibold text-foreground">{group.label}</h2>
                <div class="flex flex-col gap-3">
                  {#each group.items as item (item.id)}
                    {@render historyItem(item, compact)}
                  {/each}
                </div>
              </section>
            {/if}
          {/each}
        </div>
      {/if}
    {:else}
      <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading log…</p>
    {/if}
  </div>
</Page>
