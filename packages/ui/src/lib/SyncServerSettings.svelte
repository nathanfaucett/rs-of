<script lang="ts">
import { checkNodeHealth } from "@ofsdk/sdk";
import { onMount, type Snippet } from "svelte";
import Alert from "./Alert.svelte";
import Button from "./Button.svelte";
import Card from "./Card.svelte";
import FormField from "./Field.svelte";
import { focusFirstInvalid } from "./focus-invalid";
import Input from "./Input.svelte";

let {
  account,
  normalizeOrigin,
  signedIn,
  showAdvanced = false,
  signInBlocked = false,
  children,
}: {
  account: {
    readonly nodeOrigin: string;
    readonly nodeOriginOverridden: boolean;
    readonly error: string | null;
    readonly logoutError: string | null;
    readonly setupUrl: string | null;
    setNodeOrigin(value: string): void;
    resetNodeOrigin(): void;
    signin(): Promise<void>;
    signout(): Promise<void>;
  };
  normalizeOrigin: (value: string) => string;
  signedIn: boolean;
  showAdvanced?: boolean;
  signInBlocked?: boolean;
  children: Snippet;
} = $props();

let origin = $state("");
let overridden = $state(false);
let ready = $state(false);
let advanced = $state(false);
let busy = $state(false);
let accountBusy = $state(false);
let endpointError = $state("");
let saveError = $state("");
let saved = $state(false);
let locked = $derived(signedIn || !!account.logoutError);

async function verifyOrigin() {
  ready = false;
  endpointError = "";
  try {
    await checkNodeHealth(account.nodeOrigin);
    ready = true;
  } catch (cause) {
    endpointError = cause instanceof Error ? cause.message : "Could not reach the sync server.";
    advanced = true;
  }
  return ready;
}

onMount(() => {
  origin = account.nodeOrigin;
  overridden = account.nodeOriginOverridden;
  advanced = showAdvanced && !locked;
  if (!locked) {
    busy = true;
    void verifyOrigin().finally(() => { busy = false; });
  }
});

async function saveOrigin(event: SubmitEvent) {
  event.preventDefault();
  const form = event.currentTarget;
  if (busy || accountBusy || locked) return;
  busy = true;
  saveError = "";
  saved = false;
  try {
    const next = normalizeOrigin(origin);
    await checkNodeHealth(next);
    account.setNodeOrigin(next);
    origin = account.nodeOrigin;
    overridden = account.nodeOriginOverridden;
    ready = true;
    endpointError = "";
    saved = true;
  } catch (cause) {
    saveError = cause instanceof Error ? cause.message : "Could not save the sync server URL.";
  } finally {
    busy = false;
    if (saveError && form instanceof HTMLFormElement) await focusFirstInvalid(form);
  }
}

async function resetOrigin() {
  if (busy || accountBusy || locked) return;
  busy = true;
  saveError = "";
  saved = false;
  try {
    account.resetNodeOrigin();
    origin = account.nodeOrigin;
    overridden = account.nodeOriginOverridden;
    await verifyOrigin();
  } catch (cause) {
    saveError = cause instanceof Error ? cause.message : "Could not reset the sync server URL.";
  } finally {
    busy = false;
  }
}

async function signIn() {
  if (!ready || busy || accountBusy || signInBlocked) return;
  accountBusy = true;
  try {
    if (await verifyOrigin()) await account.signin();
  } finally {
    accountBusy = false;
  }
}

async function signOut() {
  if (accountBusy) return;
  accountBusy = true;
  try {
    await account.signout();
    if (!locked) await verifyOrigin();
  } finally {
    accountBusy = false;
  }
}
</script>

<Card title="Sync Server" description="Optional. Sign in to sync through your server. You can use this app without signing in.">
  <div class="grid gap-3">
    {@render children()}
    <details bind:open={advanced}>
      <summary class="cursor-pointer text-sm font-medium">Advanced server settings</summary>
      <form class="mt-2 grid gap-1 text-sm" onsubmit={saveOrigin}>
        <FormField
          label="Sync Server URL"
          description={locked ? "Sign out to change the sync server." : "Enter and save the URL of the server you want to sign in to."}
          issues={saveError ? [{ message: saveError }] : []}
          disabled={locked || busy || accountBusy}
          required
        >
          {#snippet children(control)}
            <Input
              {...control}
              class="font-mono"
              inputmode="url"
              name="node-origin"
              autocomplete="off"
              spellcheck="false"
              placeholder="https://unified.localhost:1355"
              bind:value={origin}
              oninput={() => { saved = false; saveError = ""; }}
            />
          {/snippet}
        </FormField>
        {#if saved}<p role="status" class="text-xs text-muted-foreground">Sync Server URL saved.</p>{/if}
        <div class="flex flex-wrap gap-2 pt-1">
          <Button variant="secondary" size="sm" type="submit" disabled={locked || busy || accountBusy}>
            {busy ? "Checking…" : "Save Sync Server URL"}
          </Button>
          {#if overridden}
            <Button variant="ghost" size="sm" type="button" disabled={locked || busy || accountBusy} onclick={resetOrigin}>Reset to default</Button>
          {/if}
        </div>
      </form>
    </details>
    {#if endpointError}<Alert tone="warning">{endpointError} Check the URL in Advanced server settings.</Alert>{/if}
    {#if account.error && account.error !== endpointError}<Alert tone="warning">{account.error}</Alert>{/if}
    {#if account.logoutError}<Alert tone="danger">{account.logoutError}</Alert>{/if}
    {#if account.setupUrl}
      <a class="text-sm font-medium text-primary underline-offset-4 hover:underline" href={account.setupUrl}>Finish Node Setup</a>
    {/if}
    <div>
      {#if locked}
        <Button variant="secondary" type="button" disabled={accountBusy} onclick={signOut}>
          {accountBusy ? "Signing out…" : account.logoutError ? "Retry sign-out" : "Sign out"}
        </Button>
        <p class="mt-2 text-xs text-muted-foreground">Signing out keeps your local data.</p>
      {:else}
        {#if signInBlocked}
          <p class="mb-2 text-xs text-muted-foreground">To switch to server sync, turn off device sync first. Your local data stays on this device.</p>
        {/if}
        <Button type="button" disabled={!ready || busy || accountBusy || signInBlocked} onclick={signIn}>
          {accountBusy ? "Opening sign-in…" : "Sign in to sync"}
        </Button>
      {/if}
    </div>
  </div>
</Card>
