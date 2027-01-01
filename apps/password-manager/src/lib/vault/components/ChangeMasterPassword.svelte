<script lang="ts">
  import { Alert, Button, Card, FormField, focusFirstInvalid, Input } from "@ofsdk/ui";
  import { application } from "$lib/auth/application.svelte";
  import { errorMessage } from "$lib/shared/messages";
  import { vaultStateModule } from "$lib/shared/state/vault.svelte";
  import { WRONG_MASTER_PASSWORD } from "$lib/user-identity";
  import NewMasterPassword from "./NewMasterPassword.svelte";

  let password = $state("");
  let newPassword = $state("");
  let newPasswordFields = $state<NewMasterPassword>();
  let busy = $state(false);
  let error = $state("");
  let passwordIssue = $state("");
  let changed = $state(false);

  async function submit(form: HTMLFormElement) {
    if (busy) return;
    let valid = true;
    busy = true;
    error = passwordIssue = "";
    changed = false;
    try {
      // During a conflict, a weak password is correct if it is the one of the account. The session checks that.
      valid = (await newPasswordFields?.validate(vaultStateModule.accountConflict)) ?? false;
      if (!valid) return;
      await application.changeMasterPassword(password, newPassword);
      password = "";
      newPasswordFields?.reset();
      changed = true;
    } catch (cause) {
      const text = errorMessage(cause, "Could not change the master password. Try again.");
      if (text === WRONG_MASTER_PASSWORD) {
        passwordIssue = text;
        valid = false;
      } else error = text;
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
    <FormField label="Current master password" issues={passwordIssue ? [{ message: passwordIssue }] : []} required>
      {#snippet children(control)}
        <Input {...control} bind:value={password} type="password" autocomplete="current-password" readOnly={busy} oninput={() => { passwordIssue = ""; }} />
      {/snippet}
    </FormField>
    <NewMasterPassword bind:this={newPasswordFields} bind:value={newPassword} label="New master password" confirmLabel="Confirm new master password" readOnly={busy} />
    <!-- A disabled button loses keyboard focus, so this one stays enabled while it works. -->
    <Button variant="default" type="submit" aria-busy={busy}>Change master password</Button>
  </form>
</Card>
