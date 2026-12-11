<script lang="ts">
import { Alert, Button, buttonVariants, Card, FormField, Input, Page, PageHeader } from "@ofsdk/ui";
import { onMount } from "svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { reminderService } from "$lib/reminders/reminder-service.svelte";
import { loggerState, templates } from "$lib/state/logger.svelte";
import SyncStatus from "$lib/ui/SyncStatus.svelte";

let blankName = $state("");
let error = $state("");
let busy = $state(false);
let signingOut = $state(false);

onMount(() => {
    void loggerState.start().catch(() => {});
});

async function createFromTemplate(templateId: string) {
    if (busy) return;
    busy = true;
    error = "";
    try {
        const log = await loggerState.createLogFromTemplate(templateId);
        await goto(resolve(`/logs/${log.id}`));
    } catch (cause) {
        error = cause instanceof Error ? cause.message : "Could not create this Log.";
    } finally {
        busy = false;
    }
}

async function createBlank() {
    if (busy) return;
    if (!blankName.trim()) {
        error = "Log name is required.";
        return;
    }
    busy = true;
    error = "";
    try {
        const log = await loggerState.createBlankLog(blankName);
        blankName = "";
        await goto(resolve(`/logs/${log.id}`));
    } catch (cause) {
        error = cause instanceof Error ? cause.message : "Could not create the Log.";
    } finally {
        busy = false;
    }
}

async function toggleReminders() {
    if (reminderService.enabled) {
        reminderService.disable();
    } else {
        await reminderService.enable();
    }
}

async function signOut() {
    if (signingOut) return;
    signingOut = true;
    try {
        await application.signout();
    } finally {
        signingOut = false;
    }
}
</script>

<svelte:head><title>Logger</title></svelte:head>

<div class="flex min-h-screen justify-center p-6">
    <Page width="narrow">
        <PageHeader
            title="Logger"
            description="Local-first logs. Works fully offline; sign in only if you want to sync."
        />
        {#if loggerState.error}<Alert tone="danger">{loggerState.error}</Alert>{/if}
        {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
        {#if error}<Alert tone="danger">{error}</Alert>{/if}
        <Card>
            <div class="flex flex-col gap-4">
                {#if application.isAuthenticated}
                    <SyncStatus />
                    <Button variant="secondary" size="md" type="button" disabled={signingOut} onclick={signOut}>
                        {signingOut ? "Signing out…" : "Sign out (keeps local Logs)"}
                    </Button>
                {:else}
                    <Button variant="secondary" size="md" type="button" onclick={() => void application.signin()}>
                        Sign in to sync
                    </Button>
                {/if}
                {#if application.error}<Alert tone="warning">{application.error}</Alert>{/if}
            </div>
        </Card>

        <div class="mt-6">
        <Card>
            <div class="flex flex-col gap-2">
                <h2 class="text-sm font-medium text-muted-foreground">Reminders</h2>
                <p class="text-xs text-muted-foreground">
                    Notifications are per-browser and only fire while Logger is running. Denied or unsupported
                    notifications leave logging and in-app next-reminder information intact.
                </p>
                <p class="text-xs" role="status">
                    Permission: {reminderService.permission} · Reminders: {reminderService.enabled ? "on" : "off"}
                </p>
                <div>
                    <Button variant="secondary" size="md" type="button" onclick={() => void toggleReminders()}>
                        {reminderService.enabled ? "Disable notifications" : "Enable notifications"}
                    </Button>
                </div>
            </div>
        </Card>
        </div>

        <div class="mt-6">
            <h2 class="text-sm font-medium text-muted-foreground mb-2">Create from a template</h2>
            <div class="flex flex-col gap-2">
                {#each templates as template (template.id)}
                    <Button variant="secondary" size="md" class="flex-col items-start gap-0.5 whitespace-normal text-left" type="button" disabled={busy} onclick={() => void createFromTemplate(template.id)}>
                        <span>{template.name}</span>
                        <span class="block text-xs">{template.description}</span>
                    </Button>
                {/each}
            </div>
        </div>

        <div class="mt-6">
            <h2 class="text-sm font-medium text-muted-foreground mb-2">Or start blank</h2>
            <Card>
                <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void createBlank(); }}>
                    <FormField id="blank-name" label="Log name" required>
                        {#snippet children(control)}
                            <Input {...control} bind:value={blankName} type="text" placeholder="e.g., Symptoms" disabled={busy} />
                        {/snippet}
                    </FormField>
                    <div>
                        <Button variant="primary" size="md" type="submit" disabled={busy}>Create blank log</Button>
                    </div>
                </form>
            </Card>
        </div>

        <div class="mt-6">
            <h2 class="text-sm font-medium text-muted-foreground mb-2">Your logs</h2>
            {#if loggerState.logs.length === 0}
                <p class="text-sm text-muted-foreground">No logs yet. Create one above.</p>
            {:else}
                <div class="flex flex-col gap-2">
                    {#each loggerState.logs as log (log.id)}
                        <a class={buttonVariants({ variant: "secondary", size: "md", class: "flex-col items-start gap-0.5 whitespace-normal text-left" })} href={resolve(`/logs/${log.id}`)}>
                            <span>{log.name}</span>
                            <span class="block text-xs">Time zone: {log.timeZone}</span>
                        </a>
                    {/each}
                </div>
            {/if}
        </div>
    </Page>
</div>
