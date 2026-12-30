<script lang="ts">
import { Alert, Button, Card, Page, PageHeader, SyncServerSettings } from "@ofsdk/ui";
import { application } from "$lib/auth/application.svelte";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import SyncStatus from "$lib/ui/SyncStatus.svelte";

let notificationBusy = $state(false);
const permission = $derived(reminderService.permission.charAt(0).toUpperCase() + reminderService.permission.slice(1));

async function toggleReminders() {
  if (notificationBusy) return;
  notificationBusy = true;
  try {
    if (reminderService.enabled) reminderService.disable();
    else await reminderService.enable();
  } finally {
    notificationBusy = false;
  }
}
</script>

<svelte:head><title>Settings | Logger</title></svelte:head>

<Page width="wide">
  <div class="mx-auto flex w-full max-w-4xl flex-col gap-6">
    <PageHeader title="Settings" description="Manage sync, notifications, and local storage for this browser." />

    <Card>
      {#if application.workspaceReady}
        <DeviceSettings />
      {:else}
        <p role="status">Checking the local workspace…</p>
      {/if}
    </Card>
    <SyncServerSettings account={application} normalizeOrigin={normalizeNodeOrigin} signedIn={application.isAuthenticated} signInBlocked={application.syncMode?.kind === "direct"}>
      <SyncStatus />
      {#if application.isAuthenticated && application.activeAccountLabel}
        <p class="text-sm text-muted-foreground">Signed in as {application.activeAccountLabel}.</p>
      {:else if application.workspaceAccount}
        <p class="text-sm text-muted-foreground">
          Showing local data for {application.workspaceAccount.label}. Sign in as {application.workspaceAccount.label} to sync offline edits, or sign in with another account to use separate local storage.
        </p>
      {:else if application.workspaceReady}
        <p class="text-sm text-muted-foreground">
          The first account you sign in with will own this workspace and sync its local logs and images.
        </p>
      {/if}
      {#if application.accountSwitchNotice}
        <Alert tone="info">{application.accountSwitchNotice}</Alert>
      {/if}
      {#if application.syncError}
        <Alert tone="warning">{application.syncError}</Alert>
      {/if}
      {#if application.syncError || application.directStatus === "error" || application.directStatus === "signaling"}
        <p>Keep editing locally. Check your connection, then retry.</p>
        <Button variant="secondary" onclick={application.retryRoom}>Retry sync</Button>
      {/if}
    </SyncServerSettings>

    <Card title="Notifications" description="Control reminders for every log in this browser. Set each log’s schedule in its own settings.">
      <div class="flex flex-col gap-4">
        <dl class="grid grid-cols-2 gap-4 text-sm">
          <div>
            <dt class="text-muted-foreground">Browser permission</dt>
            <dd class="mt-1 font-medium">{permission}</dd>
          </div>
          <div>
            <dt class="text-muted-foreground">Reminders</dt>
            <dd class="mt-1 font-medium">{reminderService.enabled ? "On" : "Off"}</dd>
          </div>
        </dl>
        <p class="sr-only" role="status">Permission: {reminderService.permission} · Reminders: {reminderService.enabled ? "on" : "off"}</p>
        <p class="text-xs leading-5 text-muted-foreground">
          Delivery is best effort while Logger is open. Your device does not receive closed-browser or push notifications.
        </p>
        {#if reminderService.permission === "denied"}
          <Alert tone="warning">Notifications are blocked. Allow them in your browser’s site settings, then return here.</Alert>
        {/if}
        <div>
          <Button variant="secondary" size="md" type="button" disabled={notificationBusy} onclick={() => void toggleReminders()}>
            {notificationBusy ? "Updating…" : reminderService.enabled ? "Disable Notifications" : "Enable Notifications"}
          </Button>
        </div>
      </div>
    </Card>
  </div>
</Page>
