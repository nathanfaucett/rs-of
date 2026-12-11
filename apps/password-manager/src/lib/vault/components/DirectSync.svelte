<script lang="ts">
import { onDestroy } from "svelte";
import { createPairing, type Invitation, type Pairing, readInvitation } from "../direct-sync";
import { syncCoordinator } from "../sync-coordinator.svelte";

let pairing = $state.raw<Pairing>();
let remote = $state.raw<Invitation>();
let pasted = $state("");
let error = $state("");
let busy = $state(false);
let closed = false;
const direct = $derived(syncCoordinator.directPeer);
const labels = {
  local: "Local only",
  waiting: "Waiting for mutual approval",
  connecting: "Connecting to peer",
  syncing: "Direct sync in progress",
  synced: "Direct sync complete",
  stopped: "Direct sync stopped",
};

onDestroy(() => {
  closed = true;
  pairing?.close();
});

async function perform(action: () => Promise<void>) {
  if (busy) return;
  busy = true;
  error = "";
  try {
    await action();
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "Direct sync could not continue.";
  } finally {
    busy = false;
  }
}

async function choosePairing(chain?: string) {
  if (pairing && pairing.chain === chain) return pairing;
  const next = await createPairing(chain);
  if (closed) {
    next.close();
    throw new Error("Pairing closed.");
  }
  pairing?.close();
  pairing = next;
  return next;
}

function create() {
  return perform(async () => {
    remote = undefined;
    await choosePairing();
  });
}

function inspect() {
  return perform(async () => {
    remote = undefined;
    const next = readInvitation(pasted);
    const local = await choosePairing(next.chain);
    if (next.key === local.key) throw new Error("Enter the other peer’s invitation.");
    remote = next;
  });
}

function approve() {
  return perform(async () => {
    if (!pairing || !remote) return;
    const local = pairing;
    pairing = undefined;
    await syncCoordinator.startDirect(local, remote);
  });
}
</script>

<section aria-label="Direct vault sync" class="flex flex-col gap-2">
  <h2 class="font-medium">Direct vault sync (experimental)</h2>
  <p class="text-sm">Share and verify invitations through a trusted channel. Approval shares encrypted history for all local vaults.</p>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if direct}
    <p role="status">{syncCoordinator.revokePending ? "Direct sync stopped. Peer revocation is pending." : labels[syncCoordinator.directStatus]}</p>
    <p class="break-all text-sm">Chain: {direct.chain}</p>
    <p class="break-all text-sm">Peer: {direct.key}</p>
    {#if !syncCoordinator.revokePending && syncCoordinator.directStatus !== "stopped"}
      <button type="button" class="btn btn-secondary btn-md" disabled={busy} onclick={syncCoordinator.requestDirect}>Sync now</button>
    {/if}
    <button type="button" class="btn btn-secondary btn-md" disabled={busy} onclick={() => perform(syncCoordinator.revokeDirect)}>{syncCoordinator.revokePending ? "Retry revocation" : "Revoke peer and stop"}</button>
    <p class="text-sm">Revocation does not erase copies already received.</p>
  {:else}
    <p role="status">{labels[syncCoordinator.directStatus]}</p>
    <button type="button" class="btn btn-secondary btn-md" disabled={busy} onclick={create}>Create invitation</button>
    {#if pairing}
      <label class="flex flex-col gap-1">
        Your invitation
        <input class="w-full border border-line p-2" readonly value={pairing.invitation} />
      </label>
    {/if}
    <label class="flex flex-col gap-1">
      Peer invitation
      <input class="w-full border border-line p-2" type="text" bind:value={pasted} oninput={() => { remote = undefined; }} maxlength="180" />
    </label>
    <button type="button" class="btn btn-secondary btn-md" disabled={busy || !pasted.trim()} onclick={inspect}>Inspect invitation</button>
    {#if remote && pairing}
      <p class="break-all text-sm">Chain: {remote.chain}</p>
      <p class="break-all text-sm">Peer: {remote.key}</p>
      <button type="button" class="btn btn-secondary btn-md" disabled={busy} onclick={approve}>Approve peer and start</button>
    {/if}
  {/if}
</section>
