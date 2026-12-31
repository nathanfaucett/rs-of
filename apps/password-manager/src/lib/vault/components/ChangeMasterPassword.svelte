<script lang="ts">
  import { Alert, Button, Card, FormField, Input } from "@ofsdk/ui";
  import { application } from "$lib/auth/application.svelte";

  let password = $state("");
  let newPassword = $state("");
  let confirmation = $state("");
  let busy = $state(false);
  let error = $state("");
  let changed = $state(false);

  async function submit() {
    if (busy) return;
    busy = true;
    error = "";
    changed = false;
    try {
      if (newPassword.length < 8) throw new Error("Use at least 8 characters for the new password.");
      if (newPassword !== confirmation) throw new Error("The passwords do not match.");
      await application.changeMasterPassword(password, newPassword);
      changed = true;
    } catch (cause) {
      error = cause instanceof Error ? cause.message : "Could not update the vault.";
    } finally {
      busy = false;
      password = newPassword = confirmation = "";
    }
  }
</script>

<Card title="Change master password" description="The new password protects the same identity keys.">
  <form class="grid gap-3" onsubmit={(event) => { event.preventDefault(); void submit(); }}>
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
    <Button variant="default" type="submit" disabled={busy}>Change master password</Button>
  </form>
</Card>
