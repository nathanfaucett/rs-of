<script lang="ts">
import ArrowLeft from "@lucide/svelte/icons/arrow-left";
import { Alert, Button, buttonVariants, Card, FormField, Input, Page, PageHeader, Select } from "@ofsdk/ui";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { type Grouping, groupings, isValidTimeZone, type ReminderSchedule } from "$lib/domain";
import { LogController } from "$lib/state/logger.svelte";
import FieldEditor from "$lib/ui/FieldEditor.svelte";
import ScheduleEditor from "$lib/ui/ScheduleEditor.svelte";

let controller = $state<LogController | undefined>(undefined);

function mustLog() {
  const log = controller?.log;
  if (!log) throw new Error("Log is not loaded.");
  return log;
}

$effect(() => {
  const id = page.params.id ?? "";
  const next = new LogController(id);
  controller = next;
  void next.start();
  return () => next.stop();
});

let name = $state("");
let timeZone = $state("");
let grouping = $state<Grouping>("day");
let firstWeekday = $state(1);
let error = $state("");
let saved = $state(false);
let busy = $state(false);

$effect(() => {
  const log = controller?.log;
  if (log) {
    name = log.name;
    timeZone = log.timeZone;
    grouping = log.history.grouping;
    firstWeekday = log.history.firstWeekday;
  }
});

async function saveLog() {
  if (!controller?.log || busy) return;
  error = "";
  saved = false;
  if (!name.trim()) {
    error = "Log name is required.";
    return;
  }
  if (!isValidTimeZone(timeZone.trim())) {
    error = `“${timeZone}” is not a valid IANA time zone. Use a name such as America/New_York.`;
    return;
  }
  busy = true;
  try {
    await controller.updateLog({
      name: name.trim(),
      timeZone: timeZone.trim(),
      history: { grouping, firstWeekday },
    });
    saved = true;
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Could not save settings. Try again.";
  } finally {
    busy = false;
  }
}

async function saveSchedule(schedule: ReminderSchedule | null) {
  if (!controller) return;
  await controller.updateLog({ schedule });
}
</script>

<svelte:head><title>Log Settings | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
    {#if controller?.error}
      <Alert tone="danger">{controller.error} Reload the page to try again.</Alert>
    {:else if controller?.history}
      {@const log = mustLog()}
      <div class="flex flex-col gap-5">
        <a class="inline-flex items-center gap-2 self-start rounded-md text-sm text-muted-foreground transition-colors hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" href={resolve(`/logs/${log.id}`)}>
          <ArrowLeft class="size-4" aria-hidden="true" />
          Back to History
        </a>
        <PageHeader title="Log Settings" description={`Configure ${log.name}, its fields, and reminders.`}>
          {#snippet actions()}
            <a class={buttonVariants({ variant: "secondary" })} href={resolve(`/logs/${log.id}`)}>View History</a>
          {/snippet}
        </PageHeader>
      </div>

      <Card title="General" description="Change the log name, time zone, and default history layout.">
        <form class="flex flex-col gap-5" onsubmit={(event) => { event.preventDefault(); void saveLog(); }}>
          {#if error}<Alert tone="danger">{error}</Alert>{/if}
          {#if saved}<p class="text-sm text-primary" role="status">Settings saved.</p>{/if}
          <FormField id="log-name" label="Log Name" required>
            {#snippet children(control)}
              <Input {...control} name="log-name" autocomplete="off" bind:value={name} type="text" required disabled={busy} />
            {/snippet}
          </FormField>
          <FormField id="log-timezone" label="Time Zone" description="Used for history groups and reminder times." required>
            {#snippet children(control)}
              <Input {...control} name="time-zone" autocomplete="off" bind:value={timeZone} type="text" required disabled={busy} placeholder="e.g., America/New_York…" />
            {/snippet}
          </FormField>
          <div class="grid gap-4 sm:grid-cols-2">
            <FormField id="log-grouping" label="Default History Grouping">
              {#snippet children(control)}
                <Select {...control} name="history-grouping" bind:value={grouping} disabled={busy}>
                  {#each groupings as option (option)}
                    <option value={option}>{option === "none" ? "No grouping" : `By ${option}`}</option>
                  {/each}
                </Select>
              {/snippet}
            </FormField>
            <FormField id="log-first-weekday" label="First Day of Week">
              {#snippet children(control)}
                <Select {...control} name="first-weekday" bind:value={firstWeekday} disabled={busy}>
                  {#each ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"] as label, index (index)}
                    <option value={index}>{label}</option>
                  {/each}
                </Select>
              {/snippet}
            </FormField>
          </div>
          <div class="flex justify-end border-t pt-4">
            <Button variant="primary" size="md" type="submit" disabled={busy}>{busy ? "Saving…" : "Save Settings"}</Button>
          </div>
        </form>
      </Card>

      <Card title="Reminder Schedule" description="Choose when this log should remind you. Browser notifications must be enabled in App Settings.">
        <ScheduleEditor schedule={log.schedule} timeZone={log.timeZone} onSave={saveSchedule} />
      </Card>

      <Card title="Fields" description="Add the information each entry records. Archived fields remain visible in old entries.">
        <FieldEditor fields={controller?.fields ?? []} logId={log.id} timeZone={log.timeZone} onSave={(next) => controller?.saveFields(next) ?? Promise.resolve()} />
      </Card>
    {:else}
      <p class="py-16 text-center text-sm text-muted-foreground" role="status">Loading settings…</p>
    {/if}
  </div>
</Page>
