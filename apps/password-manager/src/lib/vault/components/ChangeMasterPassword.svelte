<script lang="ts">
  import { Alert, Button, Card, FormField, focusFirstInvalid, Input } from "@ofsdk/ui";
  import { application } from "$lib/auth/application.svelte";
  import { errorMessage } from "$lib/shared/messages";
  import NewMasterPassword from "./NewMasterPassword.svelte";

  let password = $state("");
  let newPassword = $state("");
  let newPasswordFields = $state<NewMasterPassword>();
  let busy = $state(false);
  let error = $state("");
  let changed = $state(false);

  async function submit(form: HTMLFormElement) {
    if (busy) return;
    let valid = true;
    busy = true;
    error = "";
    changed = false;
    try {
      valid = (await newPasswordFields?.validate()) ?? false;
      if (!valid) return;
      await application.changeMasterPassword(password, newPassword);
      password = "";
      newPasswordFields?.reset();
      changed = true;
    } catch (cause) {
      error = errorMessage(cause, "Could not change the master password. Try again.");
    } finally {
      busy = false;
      if (!valid) void focusFirstInvalid(form);
    }
  }
</script>

<Card title="Change master password" description="The new password opens the same vaults. Your items do not change.">
  <form class="grid gap-3" onsubmit={(event) => { event.preventDefault(); void submit(event.currentTarget); }}>
    {#if error}<Alert tone="danger">{error}</Alert>{/if}
    {#if changed}<p role="status">Master password changed.</p>{/if}
    <FormField label="Current master password" required>
      {#snippet children(control)}
        <Input {...control} bind:value={password} type="password" autocomplete="current-password" disabled={busy} />
      {/snippet}
    </FormField>
    <NewMasterPassword bind:this={newPasswordFields} bind:value={newPassword} label="New master password" confirmLabel="Confirm new master password" disabled={busy} />
    <Button variant="default" type="submit" disabled={busy}>Change master password</Button>
  </form>
</Card>
