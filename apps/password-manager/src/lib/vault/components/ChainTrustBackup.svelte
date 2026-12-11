<script lang="ts">
import { onDestroy } from "svelte";
import { application } from "$lib/auth/application.svelte";

let action = $state<"backup" | "restore">("backup");
let input = $state("");
let phrase = $state("");
let confirmation = $state("");
let consent = $state(false);
let result = $state("");
let error = $state("");
let busy = $state(false);
const lifetime = new AbortController();
onDestroy(() => lifetime.abort());

function select(next: "backup" | "restore") {
  action = next;
  input = phrase = confirmation = result = error = "";
  consent = false;
}

async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || !consent || (action === "backup" && phrase !== confirmation)) return;
  busy = true;
  error = result = "";
  try {
    result = await application.chainTrustBackup(action, input, phrase, consent, lifetime.signal);
  } catch {
    error = action === "backup"
      ? "Could not back up ChainTrust. Check your own invitation and Storage connection."
      : "Could not restore ChainTrust. Check the receipt, recovery phrase, account, and Storage connection. Restore requires a profile without trust for this Chain.";
  } finally {
    phrase = confirmation = "";
    consent = busy = false;
  }
}
</script>

<details class="flex flex-col gap-2">
  <summary>Service Node ChainTrust backup</summary>
  <p class="text-sm">This backs up direct-sync trust only, not vault data. It does not start or change sync.</p>
  <button type="button" class="btn btn-secondary btn-md" disabled={busy} aria-pressed={action === "backup"} onclick={() => select("backup")}>Back up trust</button>
  <button type="button" class="btn btn-secondary btn-md" disabled={busy} aria-pressed={action === "restore"} onclick={() => select("restore")}>Restore trust</button>
  <form class="flex flex-col gap-2" onsubmit={submit}>
    <label class="flex flex-col gap-1">
      {action === "backup" ? "Your direct sync invitation" : "Recovery receipt"}
      <textarea class="w-full border border-line p-2" maxlength="1024" required bind:value={input} disabled={busy}></textarea>
    </label>
    <p class="text-sm">Use a separate long, random recovery phrase. Never use your vault or Service Node password.</p>
    <label class="flex flex-col gap-1">
      Recovery phrase
      <input class="w-full border border-line p-2" type="password" autocomplete="off" minlength="24" maxlength="256" required bind:value={phrase} disabled={busy} />
    </label>
    {#if action === "backup"}
      <label class="flex flex-col gap-1">
        Confirm recovery phrase
        <input class="w-full border border-line p-2" type="password" autocomplete="off" maxlength="256" required bind:value={confirmation} disabled={busy} />
      </label>
    {/if}
    <label>
      <input type="checkbox" bind:checked={consent} disabled={busy} />
      I consent to {action === "backup" ? "send encrypted trust to" : "read encrypted trust from"} my Service Node.
    </label>
    <button class="btn btn-secondary btn-md" type="submit" disabled={busy || !consent || (action === "backup" && phrase !== confirmation)}>
      {action === "backup" ? "Upload trust backup" : "Restore trust backup"}
    </button>
  </form>
  {#if busy}<p role="status">Working…</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if result && action === "backup"}
    <p role="status">Trust backed up. Save the latest receipt outside the Service Node. Keep the recovery phrase separately.</p>
    <label class="flex flex-col gap-1">Latest recovery receipt <textarea class="w-full border border-line p-2" readonly value={result}></textarea></label>
  {:else if result}
    <p role="status">Trust restored. Copy this invitation and sign out to use direct sync. Each peer must approve the new key.</p>
    <label class="flex flex-col gap-1">New direct sync invitation <input class="w-full border border-line p-2" readonly value={result} /></label>
  {/if}
</details>
