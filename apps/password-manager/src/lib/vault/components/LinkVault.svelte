<script lang="ts">
  import { Alert, Button, Card } from "@ofsdk/ui";
  import { application } from "$lib/auth/application.svelte";
  import { vaultStateModule } from "$lib/shared/state/vault.svelte";

  let { label }: { label: string | undefined } = $props();
  let busy = $state(false);
  let error = $state("");

  async function link() {
    if (busy) return;
    busy = true;
    error = "";
    try {
      await application.linkLocalVault();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : "Could not update the vault.";
    } finally {
      busy = false;
    }
  }
</script>

<Card title="Link this vault" description="Link this vault to your signed-in account to sync its encrypted history. Sign-in alone does not sync local vaults.">
  <form class="grid gap-3" onsubmit={(event) => { event.preventDefault(); void link(); }}>
    {#if label}<p class="break-words">Vault to link: {label}</p>{/if}
    {#if error}<Alert tone="danger">{error}</Alert>{/if}
    {#if application.accountRestore !== "ready"}
      <p>Complete account restore before linking this vault.</p>
      {#if application.accountRestore === "error"}
        <Button variant="secondary" type="button" onclick={() => void application.restoreAccountVaults()}>Retry account restore</Button>
      {/if}
    {/if}
    <Button variant="default" type="submit" disabled={busy || application.accountRestore !== "ready" || vaultStateModule.accountConflict}>Link vault to account</Button>
  </form>
</Card>
