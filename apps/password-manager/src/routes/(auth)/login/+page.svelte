<script lang="ts">
import { Alert, Button, Card, Field, Page, PageHeader } from "@ofsdk/ui";;

import { onMount } from "svelte";
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";

// biome-ignore lint/complexity/useLiteralKeys: Vite exposes this flag via an index signature.
const directSyncEnabled = import.meta.env["VITE_DIRECT_VAULT_SYNC"] === "1";
let busy = $state(false);

async function handleLogin(backupOnly: boolean) {
  if (busy) return;
  busy = true;
  try {
    await application.signin(backupOnly);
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
          <a class="btn btn-secondary btn-md" href={application.setupUrl}>Open Node setup</a>
        {/if}
        {#if application.logoutError}
          <a class="btn btn-secondary btn-md" href={resolve("/")}>Return to the vault selector to retry sign-out</a>
        {:else}
          <Field id="login" label="Sign in with your identity provider">
            <div class="flex flex-col gap-3">
              <Button variant="primary" size="md" class="w-full" type="button" disabled={busy} onclick={() => handleLogin(false)}>
                {busy ? "Redirecting…" : "Sign in with IdP"}
              </Button>
              {#if directSyncEnabled}
                <Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => handleLogin(true)}>Sign in for ChainTrust backup only</Button>
              {/if}
              <p class="text-sm text-muted-foreground text-center">
                You will be redirected to your identity provider to authenticate.
              </p>
            </div>
          </Field>
        {/if}
      </div>
    </Card>
  </Page>
</div>
