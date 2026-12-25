<script lang="ts">
  import { Alert, Button, Card, FormField, Input } from "@ofsdk/ui";
  import { application } from "$lib/auth/application.svelte";
  import { accountVault } from "$lib/vault/storage/account-vaults";
  import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
  import type { VaultHandleLike } from "$lib/vault/types";

  let { vault, subject }: { vault: VaultHandleLike; subject: string } = $props();
  let password = $state("");
  let newPassword = $state("");
  let confirmation = $state("");
  let busy = $state(false);
  let error = $state("");
  let changed = $state(false);

  async function submit(link: boolean) {
    if (busy) return;
    busy = true;
    error = "";
    changed = false;
    try {
      if (link) {
        if (application.accountNeedsPasswordSetup && password !== confirmation) {
          throw new Error("The passwords do not match.");
        }
        await application.linkLocalVault(password);
      }
      else {
        if (newPassword.length < 8) throw new Error("Use at least 8 characters for the new password.");
        if (newPassword !== confirmation) throw new Error("The passwords do not match.");
        await vault.rewrapMasterPassword(password, newPassword);
        changed = true;
      }
    } catch (cause) {
      error = cause instanceof Error ? cause.message : "Could not update the vault.";
    } finally {
      busy = false;
      password = newPassword = confirmation = "";
    }
  }
</script>

{#if subject === LOCAL_IDENTITY_SUBJECT && application.isAuthenticated}
  <Card title="Link this vault" description="Link this vault to your signed-in account to sync its encrypted history. Sign-in alone does not sync local vaults.">
    <form class="grid gap-3" onsubmit={(event) => { event.preventDefault(); void submit(true); }}>
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
      {#if application.accountRestore !== "ready"}
        <p>Complete account restore before linking this vault.</p>
        {#if application.accountRestore === "error"}
          <Button variant="secondary" type="button" onclick={() => void application.restoreAccountVaults()}>Retry account restore</Button>
        {/if}
      {/if}
      <FormField label="Account master password" required>
        {#snippet children(control)}
          <Input {...control} bind:value={password} type="password" autocomplete="current-password" minlength={8} disabled={busy} />
        {/snippet}
      </FormField>
      {#if application.accountNeedsPasswordSetup}
        <FormField label="Confirm account master password" required>
          {#snippet children(control)}
            <Input {...control} bind:value={confirmation} type="password" autocomplete="new-password" minlength={8} disabled={busy} />
          {/snippet}
        </FormField>
      {/if}
      <Button variant="primary" type="submit" disabled={busy || application.accountRestore !== "ready"}>Link vault to account</Button>
    </form>
  </Card>
{:else if accountVault(vault.databaseName)}
  <Card title="Change master password" description="The new password protects the same account identity and vault keys.">
    <form class="grid gap-3" onsubmit={(event) => { event.preventDefault(); void submit(false); }}>
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
      {#if changed}<p role="status">Master password changed.</p>{/if}
      <FormField label="Current account master password" required>
        {#snippet children(control)}
          <Input {...control} bind:value={password} type="password" autocomplete="current-password" disabled={busy} />
        {/snippet}
      </FormField>
      <FormField label="New account master password" required>
        {#snippet children(control)}
          <Input {...control} bind:value={newPassword} type="password" autocomplete="new-password" minlength={8} disabled={busy} />
        {/snippet}
      </FormField>
      <FormField label="Confirm new master password" required>
        {#snippet children(control)}
          <Input {...control} bind:value={confirmation} type="password" autocomplete="new-password" minlength={8} disabled={busy} />
        {/snippet}
      </FormField>
      <Button variant="primary" type="submit" disabled={busy}>Change master password</Button>
    </form>
  </Card>
{/if}
