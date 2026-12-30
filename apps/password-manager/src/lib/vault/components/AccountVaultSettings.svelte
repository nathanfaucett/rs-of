<script lang="ts">
  import { Alert, Button, Card, FormField, Input } from "@ofsdk/ui";
  import { application } from "$lib/auth/application.svelte";
  import { vaultStateModule } from "$lib/shared/state/vault.svelte";
  import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";

  let { subject, label }: { subject?: string; label: string | null | undefined } = $props();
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
        await application.linkLocalVault();
      }
      else {
        if (newPassword.length < 8) throw new Error("Use at least 8 characters for the new password.");
        if (newPassword !== confirmation) throw new Error("The passwords do not match.");
        await application.changeMasterPassword(password, newPassword);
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
      {#if label}<p class="break-words">Vault to link: {label}</p>{/if}
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
      {#if application.accountRestore !== "ready"}
        <p>Complete account restore before linking this vault.</p>
        {#if application.accountRestore === "error"}
          <Button variant="secondary" type="button" onclick={() => void application.restoreAccountVaults()}>Retry account restore</Button>
        {/if}
      {/if}
      <Button variant="primary" type="submit" disabled={busy || application.accountRestore !== "ready" || vaultStateModule.accountConflict}>Link vault to account</Button>
    </form>
  </Card>
{/if}
{#if vaultStateModule.profileUnlocked}
  <Card title="Change master password" description="The new password protects the same identity keys.">
    <form class="grid gap-3" onsubmit={(event) => { event.preventDefault(); void submit(false); }}>
      {#if error}<Alert tone="danger">{error}</Alert>{/if}
      {#if changed}<p role="status">Master password changed.</p>{/if}
      <FormField label="Current master password" required>
        {#snippet children(control)}
          <Input {...control} bind:value={password} type="password" autocomplete="current-password" disabled={busy} />
        {/snippet}
      </FormField>
      <FormField label="New master password" required>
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
