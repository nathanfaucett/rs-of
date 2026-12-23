<script lang="ts">
import { checkNodeHealth } from "@ofsdk/sdk";
import { Alert, Button, Card, Page, PageHeader } from "@ofsdk/ui";
import { application } from "$lib/auth/application.svelte";
import { normalizeNodeOrigin } from "$lib/auth/node-origin";
import DeviceSettings from "$lib/devices/DeviceSettings.svelte";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import SyncStatus from "$lib/ui/SyncStatus.svelte";

let accountBusy = $state(false);
let notificationBusy = $state(false);
let nodeOrigin = $state(application.nodeOrigin);
let nodeOriginOverridden = $state(application.nodeOriginOverridden);
let nodeError = $state<string | null>(null);
let nodeSaved = $state(false);
let nodeSaving = $state(false);
const permission = $derived(reminderService.permission.charAt(0).toUpperCase() + reminderService.permission.slice(1));

function editNodeOrigin() {
  nodeSaved = false;
  nodeError = null;
}

function saveNodeOrigin(event: SubmitEvent) {
  event.preventDefault();
  if (nodeSaving) return;
  nodeSaving = true;
  nodeError = null;
  nodeSaved = false;
  void (async () => {
    try {
      const normalized = normalizeNodeOrigin(nodeOrigin);
      await checkNodeHealth(normalized);
      application.setNodeOrigin(normalized);
      nodeOrigin = application.nodeOrigin;
      nodeOriginOverridden = application.nodeOriginOverridden;
      nodeSaved = true;
    } catch (cause) {
      nodeError = cause instanceof Error ? cause.message : "Could not save the Node URL.";
    } finally {
      nodeSaving = false;
    }
  })();
}

function resetNodeOrigin() {
  if (nodeSaving) return;
  nodeSaving = true;
  nodeError = null;
  nodeSaved = false;
  try {
    application.resetNodeOrigin();
    nodeOrigin = application.nodeOrigin;
    nodeOriginOverridden = false;
  } catch (cause) {
    nodeError = cause instanceof Error ? cause.message : "Could not reset the Node URL.";
  } finally {
    nodeSaving = false;
  }
}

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

    <Card><DeviceSettings /></Card>

    <Card title="Sync Server" description="Optional. Sign in to back up and synchronize your logs through your server. Local logging always works.">
        <div class="flex flex-col gap-5">
        <SyncStatus />
        <details>
        <summary class="cursor-pointer text-sm font-medium">Advanced server settings</summary>
        <form class="mt-2 grid gap-1 text-sm" onsubmit={saveNodeOrigin}>
          <label for="node-origin" class="font-medium">Node URL</label>
          <input
            id="node-origin"
            class="w-full rounded-md border border-border bg-background p-2 font-mono"
            inputmode="url"
            name="node-origin"
            autocomplete="off"
            spellcheck="false"
            placeholder="https://unified.localhost:1355"
            bind:value={nodeOrigin}
            disabled={application.isAuthenticated || nodeSaving}
            oninput={editNodeOrigin}
            required
          />
          <p class="text-xs text-muted-foreground">
            {application.isAuthenticated
              ? "Sign out to change the Node this browser signs in to."
              : "The Node this browser signs in to. Use it to point at another Node when sign-in is unavailable."}
          </p>
          {#if nodeError}<p class="text-xs text-destructive">{nodeError}</p>{/if}
          {#if nodeSaved}<p class="text-xs text-muted-foreground">Node URL saved. Sign in to use it.</p>{/if}
          <div class="flex flex-wrap gap-2 pt-1">
            <Button variant="secondary" size="sm" type="submit" disabled={application.isAuthenticated || nodeSaving}>
              {nodeSaving ? "Checking…" : "Save Node URL"}
            </Button>
            {#if nodeOriginOverridden}
              <Button variant="ghost" size="sm" type="button" disabled={application.isAuthenticated || nodeSaving} onclick={resetNodeOrigin}>
                Reset to default
              </Button>
            {/if}
          </div>
        </form>
        {#if application.error}<Alert tone="warning">{application.error}</Alert>{/if}
        </details>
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
            {#if application.syncMode?.kind === "direct"}
              <p class="mb-2 text-xs text-muted-foreground">To switch to server sync, select Turn off device sync under Sync code and reset options. Your logs and images stay on this device.</p>
            {/if}
            <Button variant="primary" size="md" type="button" disabled={accountBusy || application.syncMode?.kind === "direct"} onclick={() => void signIn()}>
              {accountBusy ? "Opening Sign In…" : "Sign In to Sync"}
            </Button>
          {/if}
        </div>
      </div>
    </Card>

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
