<script lang="ts">
/**
 * Editor for a Log's zero-or-one Reminder Schedule. Recurrence validation and
 * the next-occurrence calculation live in the domain module; this component
 * only edits the configuration.
 */
import Plus from "@lucide/svelte/icons/plus";
import Trash2 from "@lucide/svelte/icons/trash-2";
import { Alert, Button, Checkbox, FormField, Input, Select } from "@ofsdk/ui";
import { untrack } from "svelte";
import {
  describeSchedule,
  nextOccurrence,
  type Recurrence,
  type ReminderSchedule,
  validateSchedule,
  wallClockOf,
} from "$lib/domain";

const weekdayNames = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

let {
  schedule,
  timeZone,
  onSave,
}: {
  schedule: ReminderSchedule | null;
  timeZone: string;
  onSave: (next: ReminderSchedule | null) => Promise<void>;
} = $props();

// The editor captures the initial schedule once; later edits are local draft state.
let enabled = $state(untrack(() => schedule?.enabled ?? false));
let times = $state<string[]>(untrack(() => schedule?.times ?? ["20:00"]));
let recurrenceKind = $state<Recurrence["kind"]>(untrack(() => schedule?.recurrence.kind ?? "everyNDays"));
let intervalN = $state(untrack(() => String(schedule?.recurrence.n ?? 1)));
let weekdays = $state<number[]>(untrack(() => (schedule?.recurrence.kind === "everyNWeeks" ? [...schedule.recurrence.weekdays] : [1])));
let monthDaysText = $state(
  untrack(() => (schedule?.recurrence.kind === "everyNMonths" ? schedule.recurrence.monthDays.join(",") : "1"))
);
let startDate = $state(untrack(() => schedule?.startDate ?? ""));
let endDate = $state(untrack(() => schedule?.endDate ?? ""));
let offsetMinutes = $state(untrack(() => String(schedule?.offsetMinutes ?? 0)));
let issues = $state<string[]>([]);
let saved = $state(false);
let busy = $state(false);

function recurrence(): Recurrence {
  const n = Math.max(1, Number.parseInt(intervalN, 10) || 1);
  if (recurrenceKind === "everyNWeeks") return { kind: "everyNWeeks", n, weekdays: [...weekdays].sort((a, b) => a - b) };
  if (recurrenceKind === "everyNMonths") {
    const monthDays = monthDaysText
      .split(",")
      .map((entry) => Number.parseInt(entry.trim(), 10))
      .filter((day) => Number.isInteger(day) && day >= 1 && day <= 31);
    return { kind: "everyNMonths", n, monthDays: [...new Set(monthDays)].sort((a, b) => a - b) };
  }
  return { kind: "everyNDays", n };
}

function buildSchedule(): ReminderSchedule {
  return {
    enabled,
    times: [...new Set(times.filter((time) => time))].sort(),
    recurrence: recurrence(),
    ...(startDate ? { startDate } : {}),
    ...(endDate ? { endDate } : {}),
    ...(Number.parseInt(offsetMinutes, 10) > 0 ? { offsetMinutes: Number.parseInt(offsetMinutes, 10) } : {}),
  };
}

const previewSchedule = $derived(buildSchedule());
const next = $derived(
  previewSchedule.enabled && validateSchedule(previewSchedule).length === 0
    ? nextOccurrence(previewSchedule, timeZone, new Date().toISOString())
    : undefined
);

function addTime() {
  times = [...times, "20:00"];
}

function toggleWeekday(weekday: number, checked: boolean) {
  weekdays = checked ? [...weekdays, weekday] : weekdays.filter((entry) => entry !== weekday);
}

async function save() {
  if (busy) return;
  issues = [];
  saved = false;
  const nextSchedule = enabled ? buildSchedule() : null;
  if (nextSchedule) {
    const found = validateSchedule(nextSchedule);
    if (found.length > 0) {
      issues = found;
      return;
    }
  }
  busy = true;
  try {
    await onSave(nextSchedule);
    saved = true;
  } catch (cause) {
    issues = [cause instanceof Error ? cause.message : "Could not save the schedule."];
  } finally {
    busy = false;
  }
}
</script>

<div class="flex flex-col gap-5">
  <label class="flex min-h-10 items-center gap-3 text-sm font-medium" for="schedule-enabled">
    <Checkbox id="schedule-enabled" checked={enabled} disabled={busy} onCheckedChange={(checked) => { enabled = checked === true; }} />
    Reminder schedule enabled
  </label>

  {#if enabled}
    <FormField id="schedule-times" label="Reminder times (local, in the Log's time zone)">
      {#snippet children()}
        <div class="flex flex-col gap-1">
          {#each times as time, index (index)}
            <div class="flex items-center gap-2">
              <Input type="time" value={time} disabled={busy} aria-label={`Reminder time ${index + 1}`}
                oninput={(event) => { times = times.map((entry, i) => (i === index ? event.currentTarget.value : entry)); }} />
              <Button variant="ghost" size="icon" type="button" title="Remove time" aria-label="Remove time" disabled={busy} onclick={() => { times = times.filter((_, i) => i !== index); }}>
                <Trash2 class="size-4" aria-hidden="true" />
              </Button>
            </div>
          {/each}
          <div>
            <Button variant="secondary" size="icon" type="button" title="Add Time" aria-label="Add Time" disabled={busy} onclick={addTime}>
              <Plus class="size-4" aria-hidden="true" />
            </Button>
          </div>
        </div>
      {/snippet}
    </FormField>

    <FormField id="schedule-recurrence" label="Repeat">
      {#snippet children()}
        <div class="flex flex-wrap items-center gap-2">
          <Select bind:value={recurrenceKind} disabled={busy} aria-label="Recurrence kind">
            <option value="everyNDays">Every N days</option>
            <option value="everyNWeeks">Every N weeks on weekdays</option>
            <option value="everyNMonths">Every N months on days</option>
          </Select>
          <Input type="number" min="1" step="1" bind:value={intervalN} class="w-20" disabled={busy} aria-label="Interval N" />
          {#if recurrenceKind === "everyNWeeks"}
            <div class="flex flex-wrap gap-2">
              {#each weekdayNames as name, weekday (weekday)}
                <label class="flex items-center gap-1 text-sm" for="weekday-{weekday}">
                  <Checkbox id="weekday-{weekday}" checked={weekdays.includes(weekday)} disabled={busy}
                    onCheckedChange={(checked) => toggleWeekday(weekday, checked === true)} />
                  {name}
                </label>
              {/each}
            </div>
          {:else if recurrenceKind === "everyNMonths"}
            <Input type="text" bind:value={monthDaysText} placeholder="Month days, e.g. 1,15" class="w-40" disabled={busy} aria-label="Month days" />
          {/if}
        </div>
      {/snippet}
    </FormField>

    <div class="flex flex-wrap gap-2">
      <FormField id="schedule-start" label="Start date (optional)">
        {#snippet children(control)}
          <Input {...control} type="date" bind:value={startDate} disabled={busy} />
        {/snippet}
      </FormField>
      <FormField id="schedule-end" label="End date (optional)">
        {#snippet children(control)}
          <Input {...control} type="date" bind:value={endDate} disabled={busy} />
        {/snippet}
      </FormField>
      <FormField id="schedule-offset" label="Remind minutes before">
        {#snippet children(control)}
          <Input {...control} type="number" min="0" max="1440" bind:value={offsetMinutes} class="w-24" disabled={busy} />
        {/snippet}
      </FormField>
    </div>

    <p class="rounded-lg bg-muted/50 p-3 text-xs leading-5 text-muted-foreground">
      {describeSchedule(previewSchedule)}
      {#if next}
        · next reminder {wallClockOf(next, timeZone)} ({next})
      {:else if previewSchedule.enabled}
        · no future occurrence
      {/if}
      · reminders are best-effort while Logger is running in this browser
    </p>
  {/if}

  {#if issues.length > 0}
    <Alert tone="danger">
      <ul class="list-disc pl-4">
        {#each issues as issue (issue)}<li>{issue}</li>{/each}
      </ul>
    </Alert>
  {/if}
  {#if saved}<p class="text-sm text-primary" role="status">Schedule saved.</p>{/if}
  <div class="flex justify-end border-t pt-4"><Button variant="primary" size="md" type="button" disabled={busy} onclick={() => void save()}>{busy ? "Saving…" : "Save Schedule"}</Button></div>
</div>
