<script lang="ts">
import { Alert, Button, buttonVariants, Card, Page, PageHeader } from "@ofsdk/ui";

import { onMount } from "svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";

let busy = $state(false);

async function handleLogin() {
  if (busy) return;
  busy = true;
  try {
    await application.signin();
    if (application.isAuthenticated) await goto(resolve("/"));
  } finally {
    busy = false;
  }
}

onMount(() => {
  void application.restore().then(() => {
    if (application.isAuthenticated) void goto(resolve("/"));
  });
});
</script>

<svelte:head><title>Sign in | Password Manager</title></svelte:head>

<div class="flex min-h-screen items-center justify-center p-6 bg-background">
  <Page width="narrow">
    <PageHeader title="Sign in to sync" description="Sign in to your Sync Server to upload or restore encrypted vault history. You do not need an account to use local vaults." />
    <Card>
      <div class="flex flex-col gap-4">
        {#if application.error}
          <Alert tone="danger">{application.error}</Alert>
        {/if}
        {#if application.setupUrl}
          <a class={buttonVariants({ variant: "secondary", size: "md" })} href={application.setupUrl}>Open Node setup</a>
        {/if}
        {#if application.syncMode?.kind === "direct"}
          <p>This vault database uses direct sync, not signed-in Storage.</p>
          <a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/settings")}>Open Device settings</a>
        {:else if application.logoutError}
          <a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Return to the vault selector to retry sign-out</a>
        {:else}
          <p class="text-sm text-muted-foreground">Use your server account on the next screen. You still need your vault master password to unlock any restored vault.</p>
          <p class="text-sm text-muted-foreground">Signing in sets this browser profile to use server sync, not direct device sync. Signing out stops sync but does not change that choice.</p>
          <div>
            <Button variant="primary" size="md" class="w-full" type="button" disabled={busy} onclick={handleLogin}>
              {busy ? "Redirecting…" : "Sign in with IdP"}
            </Button>
          </div>
        {/if}
        {#if !application.logoutError}
          <a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/")}>Continue with local vaults</a>
        {/if}
      </div>
    </Card>
  </Page>
</div>
