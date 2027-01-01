<script lang="ts">
import Alert from "./Alert.svelte";
import Button from "./Button.svelte";
import { buttonVariants } from "./button-variants";
import Card from "./Card.svelte";
import Page from "./Page.svelte";
import PageHeader from "./PageHeader.svelte";

let { error, complete, retry, local, retryHref }: {
  error: string;
  complete?: string;
  retry?: () => Promise<string | null>;
  local?: { href: string; label: string };
  retryHref?: string;
} = $props();

let busy = $state(false);
let retryError = $state("");

async function tryAgain() {
  if (!retry || busy) return;
  busy = true;
  retryError = "";
  try {
    retryError = await retry() ?? "";
  } catch (cause) {
    retryError = cause instanceof Error ? cause.message : "Could not start sign-in.";
  } finally {
    busy = false;
  }
}
</script>

{#snippet feedback()}
<Page width="narrow">
  <PageHeader title="Sign in" />
  <Card>
    <div class="flex flex-col gap-4">
      {#if error}
        <Alert tone="danger" title="Could not complete sign-in">{retryError || error}</Alert>
        {#if busy}<p role="status">Opening sign-in…</p>{/if}
        <div class="flex flex-wrap gap-2">
          {#if retry}
            <Button variant="default" size="md" disabled={busy} onclick={tryAgain}>Try again</Button>
          {:else if retryHref}
            <a href={retryHref} class={buttonVariants({ variant: "default", size: "md" })}>Try again</a>
          {/if}
          {#if local}
            <a href={local.href} data-sveltekit-reload class={buttonVariants({ variant: "secondary", size: "md" })}>{local.label}</a>
          {/if}
        </div>
      {:else}
        <p role="status">{complete || "Completing sign-in…"}</p>
      {/if}
    </div>
  </Card>
</Page>
{/snippet}

{#if local}
  <a href="#main-content" class="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-card focus:p-3">Skip to content</a>
  <main id="main-content" tabindex="-1" class="flex min-h-screen items-center justify-center bg-background p-6">
    {@render feedback()}
  </main>
{:else}
  {@render feedback()}
{/if}
