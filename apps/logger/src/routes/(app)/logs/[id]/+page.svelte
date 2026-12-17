<script lang="ts">
import CalendarPlus from "@lucide/svelte/icons/calendar-plus";
import ChevronRight from "@lucide/svelte/icons/chevron-right";
import Plus from "@lucide/svelte/icons/plus";
import Settings from "@lucide/svelte/icons/settings";
import Trash2 from "@lucide/svelte/icons/trash-2";
import Undo2 from "@lucide/svelte/icons/undo-2";
import { Alert, Button, buttonVariants, Card, ConfirmDialog, Page, PageHeader, Select } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import {
  type Attachment,
  type Entry,
  formatDayOfInstant,
  formatInstant,
  formatTimeOfInstant,
  type Grouping,
  type HistoryGroup,
  type HistoryItem,
  type Summary,
  timeLabelFor,
} from "$lib/domain";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import { addEntry } from "$lib/state/add-entry.svelte";
import { LogController } from "$lib/state/logger.svelte";
import AttachmentImage from "$lib/ui/AttachmentImage.svelte";
import EntryDetailsDialog from "$lib/ui/EntryDetailsDialog.svelte";
import EntryDialog from "$lib/ui/EntryDialog.svelte";
import EntryValues from "$lib/ui/EntryValues.svelte";
import { entryValueText } from "$lib/ui/entry-value";
import SummaryDialog from "$lib/ui/SummaryDialog.svelte";

let controller = $state<LogController | undefined>(undefined);

/** Rows and tiles render before the controller publishes its Attachment map. */
const emptyAttachments: Map<string, Attachment> = new Map();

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

/** Summary dialog state: the existing Summary to read, or the instant a new one starts at. */
let summaryDialogOpen = $state(false);
let summaryDialogSummary = $state<Summary | null>(null);
let summaryDialogCreateAt = $state<string | null>(null);

/** A new Summary starts at the first instant of its group, so it stays inside that group. */
function openSummaryCreate(group: HistoryGroup) {
  summaryDialogSummary = null;
  summaryDialogCreateAt = group.startInstant;
  summaryDialogOpen = true;
}

function openSummaryDetails(summary: Summary) {
  summaryDialogSummary = summary;
  summaryDialogCreateAt = null;
  summaryDialogOpen = true;
}

/** Entry dialog state: open flag for creating an Entry from the history header. */
let entryDialogOpen = $state(false);
const logId = $derived(page.params.id ?? "");

/** The mobile bottom bar posts this request; open the same dialog for this Log. */
$effect(() => {
  const request = addEntry.request;
  if (request === 0 || addEntry.logId !== logId) return;
  entryDialogOpen = true;
  addEntry.consume();
});

/** Details dialog state: the Entry being read, if any. */
let detailsOpen = $state(false);
let detailsEntryId = $state<string | undefined>(undefined);

/** Direct removal state: the Entry the confirmation names, if any. */
let deleteOpen = $state(false);
let deleteEntryId = $state<string | undefined>(undefined);
let deleting = $state(false);
let deleteError = $state<string | null>(null);
const deleteEntryRecord = $derived(
  deleteEntryId ? (controller?.entriesById.get(deleteEntryId) ?? null) : null
);

function openEntryDialog() {
  const log = controller?.log;
  if (log) addEntry.show(log.id);
}

function openEntryDetails(entry: Entry) {
  detailsEntryId = entry.id;
  detailsOpen = true;
}

function requestDeleteEntry(entry: Entry) {
  deleteEntryId = entry.id;
  deleteError = null;
  deleteOpen = true;
}

async function confirmDeleteEntry() {
  const entryId = deleteEntryId;
  if (!controller || !entryId || deleting) return;
  deleting = true;
  deleteError = null;
  try {
    await controller.deleteEntry(entryId);
    deleteOpen = false;
  } catch (cause) {
    deleteError = cause instanceof Error ? cause.message : "Could not delete this entry.";
  } finally {
    deleting = false;
  }
}

/** Time-based label of an Entry, when the Log has a time-label field. */
function entryTimeLabel(entry: Entry): string | undefined {
  const timeZone = controller?.log?.timeZone;
  if (!timeZone) return undefined;
  for (const field of fields) {
    if (field.config.kind !== "timeLabel") continue;
    const label = timeLabelFor(field, timeZone, entry.occurredAt);
    if (label) return label;
  }
  return undefined;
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
const attachmentsById = $derived(controller?.attachmentsById ?? emptyAttachments);
/** Entries plus Summaries shown by this history. */
const recordCount = $derived((controller?.history?.entries.length ?? 0) + (controller?.history?.summaries.length ?? 0));
/** True while the grouping differs from the Log's saved default. */
const groupingOverridden = $derived(
  controller?.groupingOverride !== undefined &&
    controller.groupingOverride !== controller.log?.history.grouping
);

/** Every image attachment id of one Entry, in field order. */
function entryImageIds(entry: Entry): string[] {
  const ids: string[] = [];
  for (const field of fields) {
    if (field.config.kind !== "image") continue;
    const value = entry.values[field.id];
    if (value?.kind !== "image") continue;
    ids.push(...value.attachmentIds);
  }
  return ids;
}

interface ImageTile {
  attachment: Attachment;
  entry: Entry;
  /** The last image of an Entry carries the remaining values. */
  last: boolean;
  /** Caption of the image, when one is stored. */
  caption: string;
  /** Notes of the Entry, shown as the image caption when none is stored. */
  note: string;
}

/** One tile per image of the group; every grouping shows its tiles in a single grid. */
function groupTiles(group: HistoryGroup): ImageTile[] {
  const entries = controller?.entriesById;
  const attachments = controller?.attachmentsById;
  if (!entries || !attachments) return [];
  const tiles: ImageTile[] = [];
  for (const item of group.items) {
    if (item.kind !== "entry") continue;
    const entry = entries.get(item.id);
    if (!entry) continue;
    const found: Attachment[] = [];
    for (const id of entryImageIds(entry)) {
      const attachment = attachments.get(id);
      if (attachment) found.push(attachment);
    }
    const note = entryNoteText(entry);
    for (let index = 0; index < found.length; index += 1) {
      const attachment = found[index];
      if (!attachment) continue;
      tiles.push({
        attachment,
        entry,
        last: index === found.length - 1,
        caption: attachment.caption?.trim() ?? "",
        note,
      });
    }
  }
  return tiles;
}

/** The Entry's notes text: the caption of its images when no caption is stored. */
function entryNoteText(entry: Entry): string {
  const parts: string[] = [];
  for (const field of fields) {
    const value = entry.values[field.id];
    if (value?.kind !== "shortText" && value?.kind !== "multilineText") continue;
    const note = value.text.trim();
    if (note) parts.push(note);
  }
  return parts.join("\n").trim();
}

/** Plain-text summary of an Entry's values, for the tile's accessible name. */
function entrySummaryText(entry: Entry): string {
  const parts: string[] = [];
  for (const field of fields) {
    const text = entryValueText(field, entry.values[field.id]);
    if (text) parts.push(text);
  }
  return parts.join(", ");
}

/**
 * Label of a record inside a group. The group header already names the coarse
 * unit, so the label names the finest unit the group leaves open.
 */
function entryInstantLabel(instant: string): string {
  const timeZone = controller?.log?.timeZone;
  if (!timeZone) return instant;
  if (effectiveGrouping === "day") return formatTimeOfInstant(timeZone, instant);
  if (effectiveGrouping !== "none") return formatDayOfInstant(timeZone, instant);
  return formatInstant(timeZone, instant);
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
          <Button variant="primary" size="md" class="hidden sm:inline-flex" type="button" onclick={() => openEntryDialog()}>
            <Plus class="size-4" aria-hidden="true" />
            Add Entry
          </Button>
        {/snippet}
      </PageHeader>

      <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div class="flex items-center gap-2">
          <p class="text-sm text-muted-foreground">{recordCount} {recordCount === 1 ? "record" : "records"}</p>
          {#if groupingOverridden}
            <span class="rounded-full bg-primary/10 px-2 py-0.5 text-xs font-medium text-primary">Temporary</span>
            <button
              type="button"
              class="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-primary transition-colors hover:bg-primary/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              onclick={() => { if (controller) controller.groupingOverride = undefined; }}
            >
              <Undo2 class="size-3.5" aria-hidden="true" />
              Restore default
            </button>
          {/if}
        </div>
        <label class="flex items-center gap-2 text-sm text-muted-foreground" for="grouping">
          Group
          <Select
            id="grouping"
            class="w-auto"
            value={controller?.groupingOverride ?? log.history.grouping}
            onchange={onGroupingChange}
            aria-label="History grouping"
          >
            {#each groupingOptions as option (option.value)}
              <option value={option.value}>{option.label}{option.value === log.history.grouping ? " (default)" : ""}</option>
            {/each}
          </Select>
        </label>
      </div>

      {#snippet entryTime(entry: Entry)}
        {@const label = entryTimeLabel(entry)}
        <span class="flex flex-wrap items-center gap-2">
          <time class="text-xs font-medium" datetime={entry.occurredAt}>{entryInstantLabel(entry.occurredAt)}</time>
          {#if label}<span class="text-xs text-muted-foreground">{label}</span>{/if}
        </span>
      {/snippet}

      {#snippet entryHeader(entry: Entry)}
        <div class="text-muted-foreground">{@render entryTime(entry)}</div>
      {/snippet}

      {#snippet entryActions(entry: Entry)}
        <Button
          variant="ghost"
          size="icon"
          title="Delete entry"
          aria-label="Delete entry"
          onclick={() => requestDeleteEntry(entry)}
        >
          <Trash2 class="size-4" aria-hidden="true" />
        </Button>
      {/snippet}

      {#snippet entryBody(entry: Entry)}
        <button
          type="button"
          class="flex w-full flex-col gap-4 rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          onclick={() => openEntryDetails(entry)}
        >
          {@render entryHeader(entry)}
          <EntryValues {entry} {fields} attachments={attachmentsById} {readAttachment} />
        </button>
      {/snippet}

      {#snippet summaryBody(summary: Summary)}
        <button
          type="button"
          class="flex w-full flex-col gap-2 rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          onclick={() => openSummaryDetails(summary)}
        >
          <span class="text-xs font-medium text-muted-foreground">Summary · {formatInstant(log.timeZone, summary.occurredAt)}</span>
          <span class="whitespace-pre-wrap break-words text-sm leading-6">{summary.text}</span>
        </button>
      {/snippet}

      {#snippet imageTiles(tiles: ImageTile[])}
        {#if tiles.length > 0}
          <ul class="mb-4 grid grid-cols-2 gap-3 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5">
            {#each tiles as tile (tile.attachment.id)}
              {@const label = entryTimeLabel(tile.entry)}
              <li class="flex flex-col gap-2">
                <button
                  type="button"
                  class="flex flex-col gap-1 rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  onclick={() => openEntryDetails(tile.entry)}
                >
                  <span class="sr-only">{entrySummaryText(tile.entry)}</span>
                  <AttachmentImage attachment={tile.attachment} {readAttachment} layout="grid" />
                  <span class="text-xs font-medium text-foreground">{entryInstantLabel(tile.entry.occurredAt)}</span>
                  {#if label}<span class="text-xs text-muted-foreground">{label}</span>{/if}
                  {#if tile.caption}
                    <p class="mb-0 break-words text-xs text-muted-foreground">{tile.caption}</p>
                  {/if}
                  {#if tile.note}
                    <p class="mb-0 break-words text-xs text-muted-foreground">{tile.note}</p>
                  {/if}
                  {#if tile.last}
                    <EntryValues
                      entry={tile.entry}
                      {fields}
                      attachments={attachmentsById}
                      {readAttachment}
                      withImages={false}
                      skipText={tile.note}
                    />
                  {/if}
                </button>
                <div class="flex justify-end">
                  {@render entryActions(tile.entry)}
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      {/snippet}

      {#snippet summaryGroupButton(group: HistoryGroup)}
        <Button
          variant="ghost"
          size="icon"
          type="button"
          aria-label="Add Summary"
          title="Add Summary"
          onclick={() => openSummaryCreate(group)}
        >
          <Plus class="size-4" aria-hidden="true" />
        </Button>
      {/snippet}

      {#snippet historyGroup(group: HistoryGroup)}
        {@const tiles = grouped ? groupTiles(group) : []}
        {#if dayGrouped}
          <Card title={group.label}>
            {#snippet actions()}
              {@render summaryGroupButton(group)}
            {/snippet}
            {@render imageTiles(tiles)}
            <div class="flex flex-col">
              {#each group.items as item (item.id)}
                {@render historyItem(item)}
              {/each}
            </div>
          </Card>
        {:else}
          <section>
            <div class="mb-3 flex items-center justify-between gap-2">
              <h2 class="text-sm font-semibold text-foreground">{group.label}</h2>
              {@render summaryGroupButton(group)}
            </div>
            {@render imageTiles(tiles)}
            <div class="flex flex-col gap-3">
              {#each group.items as item (item.id)}
                {@render historyItem(item)}
              {/each}
            </div>
          </section>
        {/if}
      {/snippet}

      {#snippet historyItem(item: HistoryItem)}
        {#if item.kind === "entry"}
          {@const entry = controller?.entriesById.get(item.id)}
          <!-- Every grouping puts the images of its group in one grid, so an Entry with images is not a row. -->
          {#if entry && (!grouped || entryImageIds(entry).length === 0)}
            {#if dayGrouped}
              <article class="flex items-start justify-between gap-2 border-t border-border pt-4 first:border-t-0 first:pt-0">
                <div class="min-w-0 flex-1">{@render entryBody(entry)}</div>
                {@render entryActions(entry)}
              </article>
            {:else}
              <Card>
                <div class="flex items-start justify-between gap-2">
                  <div class="min-w-0 flex-1">{@render entryBody(entry)}</div>
                  {@render entryActions(entry)}
                </div>
              </Card>
            {/if}
          {/if}
        {:else}
          {@const summary = controller?.summariesById.get(item.id)}
          {#if summary}
            {#if dayGrouped}
              <article class="border-t border-border pt-4 first:border-t-0 first:pt-0">{@render summaryBody(summary)}</article>
            {:else}
              <Card>{@render summaryBody(summary)}</Card>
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
          <Button variant="primary" size="md" class="mt-5" type="button" onclick={() => openEntryDialog()}>
            <Plus class="size-4" aria-hidden="true" />
            Add First Entry
          </Button>
        </section>
      {:else}
        <div class="flex flex-col gap-6">
          {#each controller.groups as group (group.key)}
            {@render historyGroup(group)}
          {/each}
        </div>
      {/if}

      {#if controller}
        <EntryDialog bind:open={entryDialogOpen} {controller} entry={null} />
        <ConfirmDialog
          bind:open={deleteOpen}
          title="Delete this entry?"
          description={deleteEntryRecord
            ? `${entrySummaryText(deleteEntryRecord) || "Entry"} · ${formatInstant(log.timeZone, deleteEntryRecord.occurredAt)}`
            : undefined}
          confirmLabel="Delete entry"
          busy={deleting}
          onconfirm={() => void confirmDeleteEntry()}
          onclose={() => {
            deleteError = null;
          }}
        >
          {#snippet details()}
            <p class="text-sm text-muted-foreground">Deleting removes this entry and its images.</p>
            {#if deleteError}<Alert tone="danger">{deleteError}</Alert>{/if}
          {/snippet}
        </ConfirmDialog>
        <EntryDetailsDialog
          bind:open={detailsOpen}
          {controller}
          entry={detailsEntryId ? (controller.entriesById.get(detailsEntryId) ?? null) : null}
        />
        <SummaryDialog
          bind:open={summaryDialogOpen}
          {controller}
          summary={summaryDialogSummary}
          createAt={summaryDialogCreateAt}
        />
      {/if}
    {:else}
      <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading log…</p>
    {/if}
  </div>
</Page>
