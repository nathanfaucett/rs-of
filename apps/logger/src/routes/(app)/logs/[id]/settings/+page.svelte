<script lang="ts">
import { Alert, Button, Card, FormField, Input, Page, PageHeader, Select } from "@ofsdk/ui";
import { goto } from "$app/navigation";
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
    error = `"${timeZone}" is not a valid IANA time zone.`;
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
    error = cause instanceof Error ? cause.message : "Could not save settings.";
  } finally {
    busy = false;
  }
}

async function saveSchedule(schedule: ReminderSchedule | null) {
  if (!controller) return;
  await controller.updateLog({ schedule });
}
</script>

<svelte:head><title>Settings | Logger</title></svelte:head>

<div class="flex min-h-screen justify-center p-6">
  <Page width="narrow">
    {#if controller?.history}
      {@const log = mustLog()}
      <PageHeader title="Settings" description={`Log: ${log.name}`}>
        {#snippet actions()}
          <Button variant="ghost" size="md" type="button" onclick={() => goto(resolve(`/logs/${log.id}`))}>Back to history</Button>
        {/snippet}
      </PageHeader>

      <div class="mt-4">
      <Card>
        <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void saveLog(); }}>
          {#if error}<Alert tone="danger">{error}</Alert>{/if}
          {#if saved}<p class="text-xs text-green-600" role="status">Settings saved.</p>{/if}
          <FormField id="log-name" label="Log name" required>
            {#snippet children(control)}
              <Input {...control} bind:value={name} type="text" required disabled={busy} />
            {/snippet}
          </FormField>
          <FormField id="log-timezone" label="Time zone" description="IANA time zone used for history buckets and reminder times." required>
            {#snippet children(control)}
              <Input {...control} bind:value={timeZone} type="text" required disabled={busy} placeholder="e.g., America/New_York" />
            {/snippet}
          </FormField>
          <FormField id="log-grouping" label="Default history grouping">
            {#snippet children(control)}
              <Select {...control} bind:value={grouping} disabled={busy}>
                {#each groupings as option (option)}
                  <option value={option}>{option === "none" ? "No grouping" : `By ${option}`}</option>
                {/each}
              </Select>
            {/snippet}
          </FormField>
          <FormField id="log-first-weekday" label="First day of week">
            {#snippet children(control)}
              <Select {...control} bind:value={firstWeekday} disabled={busy}>
                {#each ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"] as label, index (index)}
                  <option value={index}>{label}</option>
                {/each}
              </Select>
            {/snippet}
          </FormField>
          <div>
            <Button variant="primary" size="md" type="submit" disabled={busy}>{busy ? "Saving…" : "Save settings"}</Button>
          </div>
        </form>
      </Card>
      </div>

      <div class="mt-6">
        <h2 class="mb-2 text-sm font-medium text-muted-foreground">Reminder schedule</h2>
        <ScheduleEditor schedule={log.schedule} timeZone={log.timeZone} onSave={saveSchedule} />
      </div>

      <div class="mt-6">
        <h2 class="mb-2 text-sm font-medium text-muted-foreground">Fields</h2>
        <FieldEditor fields={controller?.fields ?? []} logId={log.id} timeZone={log.timeZone} onSave={(next) => controller?.saveFields(next) ?? Promise.resolve()} />
      </div>
    {:else}
      <p role="status">Loading…</p>
    {/if}
  </Page>
</div>
