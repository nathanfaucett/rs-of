<script lang="ts">
import { Alert, Button, Card, Page, PageHeader } from "@ofsdk/ui";
import { application } from "$lib/auth/application.svelte";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import SyncStatus from "$lib/ui/SyncStatus.svelte";

let accountBusy = $state(false);
let notificationBusy = $state(false);
const permission = $derived(reminderService.permission.charAt(0).toUpperCase() + reminderService.permission.slice(1));

async function signIn() {
  if (accountBusy) return;
  accountBusy = true;
  try {
    await application.signin();
  } finally {
    accountBusy = false;
  }
}

async function signOut() {
  if (accountBusy) return;
  accountBusy = true;
  try {
    await application.signout();
  } finally {
    accountBusy = false;
  }
}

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

    {#if application.syncMode?.kind !== "direct" || application.isAuthenticated || application.logoutError}
      <Card title="Sync & Account" description="Sign in only when you want to back up and synchronize your logs. Local logging always works.">
        <div class="flex flex-col gap-5">
        <SyncStatus />
        {#if application.error}<Alert tone="warning">{application.error}</Alert>{/if}
        {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
        {#if application.setupUrl}
          <a class="text-sm font-medium text-primary underline-offset-4 hover:underline" href={application.setupUrl}>Finish Node Setup</a>
        {/if}
        <div>
          {#if application.isAuthenticated}
            <Button variant="secondary" size="md" type="button" disabled={accountBusy} onclick={() => void signOut()}>
              {accountBusy ? "Signing Out…" : "Sign Out"}
            </Button>
            <p class="mt-2 text-xs text-muted-foreground">Signing out keeps all local logs and images.</p>
          {:else}
            <Button variant="primary" size="md" type="button" disabled={accountBusy} onclick={() => void signIn()}>
              {accountBusy ? "Opening Sign In…" : "Sign In to Sync"}
            </Button>
          {/if}
        </div>
      </div>
    </Card>
    {/if}

    <Card><DeviceSettings /></Card>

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

    <Card title="Local Data" description="Your logs and images are stored in this browser and remain available offline.">
      <p class="text-sm leading-6 text-muted-foreground">
        Signing out does not erase local data. Clearing this site’s browser data can remove logs and images, so synchronize important records first.
      </p>
    </Card>
  </div>
</Page>
