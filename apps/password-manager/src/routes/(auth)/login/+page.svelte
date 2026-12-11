<script lang="ts">
import { Alert, Button, buttonVariants, Card, FormField, Page, PageHeader } from "@ofsdk/ui";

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
    <PageHeader title="Password Manager" description="Sign in to access your vaults across devices." />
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
          <FormField id="login" label="Sign in with your identity provider">
            <div class="flex flex-col gap-3">
              <Button variant="primary" size="md" class="w-full" type="button" disabled={busy} onclick={handleLogin}>
                {busy ? "Redirecting…" : "Sign in with IdP"}
              </Button>
              <p class="text-sm text-muted-foreground text-center">
                You will be redirected to your identity provider to authenticate.
              </p>
            </div>
          </FormField>
        {/if}
      </div>
    </Card>
  </Page>
</div>
