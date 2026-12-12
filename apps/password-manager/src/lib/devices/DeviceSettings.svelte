<script lang="ts">
import { type ApprovedPeer, createRoomPhrase, deriveRoomId, getBrowserPeerStore, type PairingInvitation, type PairingState, PeerPairing, pairingFragment, parseSignalingUrl, watchApprovedPeers, watchPeerPresence } from "@ofsdk/sdk";
import { Alert, Button } from "@ofsdk/ui";
import QrScanner from "qr-scanner";
import QRCode from "qrcode";
import { onMount } from "svelte";
import { replaceState } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { application } from "$lib/auth/application.svelte";
import { isLocalHttp, readInvitation } from "./device-invitation";
import { deviceLabel, setDeviceLabel } from "./device-labels";
import { saveDeviceSettings, type VaultSyncMode } from "./vault-binding";

type PeerStore = Awaited<ReturnType<typeof getBrowserPeerStore>>;

let store = $state<PeerStore>();
let settings = $state<{ roomId: string; signalingUrl: string }>({ roomId: "", signalingUrl: "" });
let url = $state("");
let phrase = $state("");
let link = $state("");
let qr = $state("");
let label = $state("");
let pasted = $state("");
let review = $state("");
let failedRemoval = $state("");
let labels = $state<Record<string, string>>({});
let peers = $state.raw<readonly ApprovedPeer[]>([]);
let error = $state("");
let status = $state("");
let pairingState = $state.raw<PairingState>();
let pairing = $state<PeerPairing>();
let starting = $state(false);
let saving = $state(false);
let cameraOpen = $state(false);
let unwatchSettings: (() => void) | undefined;
let invitePending: PairingInvitation | undefined;
let attempt: AbortController | undefined;
const lifetime = new AbortController();
const field = "w-full rounded-md border border-border bg-background p-2 font-mono";
const rebinding = "Direct vault sync is already bound to another Room.";

function receiveLink() {
  const current = new URL(location.href);
  if (current.hash.startsWith("#of-pair-")) {
    replaceState(`${current.pathname}${current.search}`, page.state);
    try {
      invitePending = readInvitation(current.href, settingsUrl());
      if (store && settings.signalingUrl) void acceptPending();
      else status = "Save the signaling URL used by the inviting device to continue.";
    }
    catch { error = "Invalid pairing invitation"; }
  }
}

onMount(() => {
  receiveLink();
  void initialize();
  return () => {
    lifetime.abort();
    attempt?.abort();
    unwatchSettings?.();
  };
});

async function initialize() {
  try {
    const loaded = await getBrowserPeerStore();
    if (lifetime.signal.aborted) return;
    store = loaded;
    url = loaded.settings.signalingUrl;
    unwatchSettings = loaded.watchSettings((next) => {
      settings = next;
    });
    if (invitePending && url) await acceptPending();
    else if (invitePending) status = "Save the signaling URL used by the inviting device to continue.";
  } catch { error = "Could not load local device settings"; }
}

$effect(() => {
  const local = store;
  const selected = settings;
  // Switch from preview presence to the session's Room after consent.
  const mode = application.syncMode;
  if (!local || (mode?.kind === "direct" && mode.roomId !== selected.roomId)) return;
  return observePresence(local, mode);
});

function observePresence(local: PeerStore, mode: VaultSyncMode | undefined) {
  const publish = (entries: readonly ApprovedPeer[]) => {
    peers = entries;
    labels = Object.fromEntries(entries.map(({ publicKey }) => [publicKey, deviceLabel(publicKey)]));
  };
  if (mode?.kind === "direct") {
    const session = application.directSession;
    return session
      ? session.watch((next) => publish(next.peers))
      : watchApprovedPeers(local.approvals, undefined, publish);
  }
  if (!settings.roomId || !settings.signalingUrl)
    return watchApprovedPeers(local.approvals, undefined, publish);
  return watchPeerPresence(
    {
      signalingUrl: settings.signalingUrl,
      roomId: settings.roomId,
      identity: local.identity,
      approvals: local.approvals,
    },
    publish
  );
}

function settingsUrl() {
  return new URL(resolve("/settings"), location.href);
}

function fingerprint(key: string) {
  return key.match(/.{1,8}/g)?.join(" ") ?? "";
}

async function saveRoom() {
  const local = store;
  if (!local || saving) return;
  saving = true;
  error = "";
  try {
    const roomId = await deriveRoomId(phrase);
    await saveDeviceSettings({ ...local.settings, roomId });
    phrase = "";
    status = "Room selected on this device";
  } catch (cause) { error = reason(cause, ["Invalid Room phrase", rebinding], "Could not save Room"); }
  finally { saving = false; }
}

async function allowDirect() {
  if (saving) return;
  saving = true;
  error = "";
  try { await application.allowDirect(settings.roomId); }
  catch (cause) { error = cause instanceof Error ? cause.message : "Could not save vault sync consent"; }
  finally { saving = false; }
}

async function saveUrl() {
  const local = store;
  if (!local || saving) return;
  saving = true;
  error = "";
  try {
    const server = signalingUrl(url);
    await saveDeviceSettings({ ...local.settings, signalingUrl: server });
    url = server;
    status = "Signaling URL saved";
    await acceptPending();
  } catch (cause) { error = reason(cause, ["Enter a secure signaling URL ending in /v1/ws or /signaling/v1/ws"], "Could not save signaling URL"); }
  finally { saving = false; }
}

function reason(cause: unknown, known: readonly string[], fallback: string) {
  return cause instanceof Error && known.includes(cause.message) ? cause.message : fallback;
}

function signalingUrl(value: string) {
  try {
    return parseSignalingUrl(value).href;
  } catch {
    throw new Error("Enter a secure signaling URL ending in /v1/ws or /signaling/v1/ws");
  }
}

async function acceptPending() {
  const pending = invitePending;
  if (!pending) return;
  invitePending = undefined;
  await start(pending);
}

async function start(invitation?: PairingInvitation) {
  const local = store;
  if (!local || starting || pairing || !settings.signalingUrl) return;
  cameraOpen = false;
  starting = true;
  error = "";
  status = "";
  label = "";
  review = "";
  const controller = new AbortController();
  attempt = controller;
  try {
    const options = { signalingUrl: settings.signalingUrl, identity: local.identity, approvals: local.approvals, signal: controller.signal };
    const session = invitation ? await PeerPairing.request(options, invitation) : await PeerPairing.invite(options);
    if (controller.signal.aborted) return;
    pairing = session;
    session.watch((state) => {
      if (lifetime.signal.aborted) return;
      pairingState = state;
      switch (state.status) {
        case "waiting": status = invitation ? "Waiting for the inviting device" : "Waiting for a pairing request"; return;
        case "review": link = ""; qr = ""; status = ""; return;
        case "confirming": status = "Saving confirmation"; return;
        case "waiting-for-confirmation": status = "Waiting for the other device to confirm"; return;
        case "confirmed": status = "Device approved on this device. Delivery not confirmed."; break;
        case "complete": status = "Pairing complete"; break;
        case "expired": status = "Pairing expired. Create a new invitation."; break;
        case "incomplete": status = "Pairing incomplete. Create a new invitation."; break;
        case "canceled": status = "Pairing canceled"; break;
        case "rejected": status = "Pairing rejected"; break;
      }
      pairing = undefined;
      link = "";
      qr = "";
    });
    if (!invitation) {
      const details = session.invitation;
      const target = settingsUrl();
      if (!details || (target.protocol !== "https:" && !isLocalHttp(target))) throw new Error();
      target.hash = pairingFragment(details);
      const image = await QRCode.toDataURL(target.href, { width: 280 });
      if (controller.signal.aborted || pairing !== session || pairingState?.status !== "waiting") return;
      link = target.href;
      qr = image;
    }
  } catch {
    pairing?.cancel();
    pairing = undefined;
    if (!controller.signal.aborted) error = invitation ? "Invitation is no longer available" : "Could not create invitation";
  } finally { starting = false; }
}

function openScanned(value: string) {
  try { void start(readInvitation(value, settingsUrl())); }
  catch { cameraOpen = false; error = "Invalid pairing link for this app"; }
}

// biome-ignore lint/correctness/noUnusedVariables: Biome does not detect Svelte attachment references.
function scanCamera(video: HTMLVideoElement) {
  let active = true;
  const reader = new QrScanner(video, ({ data }) => {
    if (active) openScanned(data);
  }, { returnDetailedScanResult: true });
  void reader.start().catch(() => {
    if (!active) return;
    cameraOpen = false;
    error = "Camera unavailable. Open the invitation link instead.";
  });
  return () => { active = false; reader.destroy(); };
}

function reviewPasted() {
  const key = pasted.trim().toLowerCase();
  if (!/^[0-9a-f]{64}$/.test(key) || key === store?.identity.publicKey) {
    error = "Enter a different device’s 64-character public key";
    return;
  }
  error = "";
  label = "";
  review = key;
}

async function confirm(key: string) {
  const local = store;
  if (!local || saving) return;
  const session = pairing;
  saving = true;
  error = "";
  try {
    if (session) await session.confirm();
    else {
      await local.approvals.add(key);
      review = "";
      pasted = "";
      status = "Device approved on this device only";
    }
    if (label.trim() && !local.approvals.signal(key).aborted) {
      setDeviceLabel(key, label);
      labels = { ...labels, [key]: deviceLabel(key) };
    }
  } catch { error = "Could not complete approval. Check the approved list before you retry."; }
  finally { saving = false; }
}

async function remove(key: string) {
  const local = store;
  if (!local || saving) return;
  saving = true;
  error = "";
  try {
    await local.removeApproval(key);
    failedRemoval = "";
  } catch { failedRemoval = key; error = "Device is blocked here. Retry removal to save it."; }
  finally { saving = false; }
  try { if (!failedRemoval) setDeviceLabel(key, ""); }
  catch { error = "Device removed, but its local label could not be cleared."; }
}

const syncMode = $derived(application.syncMode);
const syncStatus = $derived({
  idle: "Ready for a sync request",
  connecting: "Connecting to device…",
  syncing: "Synchronizing encrypted vault history…",
  synced: "Direct vault sync complete",
  error: "Direct vault sync did not complete. Try again. Local vaults are still available.",
}[application.directStatus]);
const candidate = $derived(pairingState?.status === "review" ? pairingState.publicKey : review);
</script>

<svelte:window onhashchange={receiveLink} />

<section class="grid gap-4" aria-label="Devices">
  <h2 class="text-lg font-semibold">Devices</h2>
  <p class="text-sm text-muted-foreground">Direct sync does not need a server account. Use the same Password Manager web address and trusted signaling URL on both devices. Ask whoever runs your signaling service for its URL.</p>
  {#if error}<Alert tone="danger">{error}</Alert>{/if}
  <p class="text-sm" role="status">{status}</p>
  {#if store}
    <form class="grid gap-2 border-t border-border pt-4" onsubmit={(event) => { event.preventDefault(); void saveUrl(); }}>
      <h3 class="text-sm font-semibold">1. Set the signaling URL</h3>
      <label class="grid gap-1 text-sm">Signaling URL
        <input class={field} inputmode="url" name="signaling-url" autocomplete="off" spellcheck="false" bind:value={url} placeholder="wss://signal.example.com/v1/ws" required />
      </label>
      <div><Button variant="secondary" type="submit" disabled={saving || starting || !!pairing}>Save signaling URL</Button></div>
    </form>
    <form class="grid gap-2" onsubmit={(event) => { event.preventDefault(); void saveRoom(); }}>
      <h3 class="text-sm font-semibold">2. Select a Room</h3>
      <p class="text-sm text-muted-foreground">{settings.roomId ? "A Room is selected." : "No Room selected."} Generate a phrase on one device and copy it before saving. Enter the same phrase on the other device. This is not your vault master password.</p>
      <label class="grid gap-1 text-sm">Room phrase
        <textarea class={field} disabled={syncMode?.kind === "direct"} bind:value={phrase} rows="2" spellcheck="false" autocomplete="off" required></textarea>
      </label>
      <div class="flex flex-wrap gap-2">
        <Button variant="secondary" type="button" disabled={syncMode?.kind === "direct"} onclick={() => { phrase = createRoomPhrase(); }}>Generate Room phrase</Button>
        <Button variant="secondary" type="submit" disabled={saving || syncMode?.kind === "direct"}>Select Room</Button>
      </div>
    </form>

    <div class="grid gap-2 border-t border-border pt-4">
      <h3 class="text-sm font-semibold">3. Allow vault sync</h3>
      {#if syncMode?.kind === "direct"}
        <p class="text-sm">Direct vault sync is bound to this Room.</p>
        <p class="text-sm" role="status">{syncStatus}</p>
      {:else if syncMode?.kind === "storage" || application.isAuthenticated}
        <p class="text-sm">Direct sync is unavailable with signed-in server sync. To switch modes, restore an encrypted backup in a new browser profile.</p>
      {:else}
        <p class="text-sm">Allow sync on both devices. This allows approved devices to exchange all encrypted vault history in this browser profile, even while locked. You cannot change the bound Room or switch to server sync in this profile.</p>
                {#if !settings.roomId || !settings.signalingUrl}<p class="text-sm text-muted-foreground">Save a signaling URL and select a Room first.</p>{/if}
        <div><Button variant="secondary" type="button" disabled={saving || !settings.roomId || !settings.signalingUrl} onclick={() => void allowDirect()}>Allow direct vault sync</Button></div>
      {/if}
    </div>

    <h3 class="border-t border-border pt-4 text-sm font-semibold">4. Add a device</h3>
    <p class="text-sm text-muted-foreground">Create an invitation on one device. On the other, scan the QR code or open the link. Compare fingerprints and confirm on both devices. Invitations expire after 5 minutes.</p>
    {#if !settings.signalingUrl}<p class="text-sm text-muted-foreground">Save the signaling URL before using an invitation.</p>{/if}
    <div class="flex flex-wrap gap-2">
      <Button variant="secondary" type="button" disabled={!settings.signalingUrl || starting || !!pairing || cameraOpen} onclick={() => void start()}>Create invitation</Button>
      <Button variant="secondary" type="button" disabled={!settings.signalingUrl || starting || !!pairing || cameraOpen} onclick={() => { error = ""; cameraOpen = true; }}>Scan invitation</Button>
      {#if starting || pairing}<Button variant="secondary" type="button" disabled={saving} onclick={() => { pairing?.cancel(); attempt?.abort(); }}>Cancel pairing</Button>{/if}
    </div>
    {#if cameraOpen}
      <video {@attach scanCamera} class="max-w-full" aria-label="Pairing camera" muted playsinline></video>
      <div><Button variant="secondary" type="button" onclick={() => { cameraOpen = false; }}>Stop camera</Button></div>
    {/if}
    {#if qr}
      <img src={qr} width="280" height="280" alt="Pairing QR code" />
      <label class="grid gap-1 text-sm">Invitation link<input class={field} readonly value={link} /></label>
      <div><Button variant="secondary" type="button" onclick={async () => {
        try { await navigator.clipboard.writeText(link); }
        catch { error = "Could not copy link. Select and copy it manually."; }
      }}>Copy link</Button></div>
    {/if}
    <form class="grid gap-2 rounded-md border border-border p-3" onsubmit={(event) => { event.preventDefault(); reviewPasted(); }}>
      <h4 class="text-sm font-semibold">Manual approval</h4>
      <p class="text-sm text-muted-foreground">Manual approval applies only to this device. Approve the other device separately.</p>
      <label class="grid gap-1 text-sm">This device’s public key
        <input class={field} readonly value={store.identity.publicKey} />
      </label>
      <label class="grid gap-1 text-sm">Paste public key<input class={field} bind:value={pasted} required /></label>
      <div><Button variant="secondary" type="submit" disabled={starting || !!pairing || saving}>Review key</Button></div>
    </form>
    {#if candidate}
      <div class="grid gap-2 rounded-md border border-border p-3">
        <p>Compare the fingerprint with the public key shown on the other device.</p>
        <code class="break-all">{fingerprint(candidate)}</code>
        <label class="grid gap-1 text-sm">Device label<input class={field} bind:value={label} maxlength="80" /></label>
        <div class="flex gap-2">
          <Button variant="primary" type="button" disabled={saving} onclick={() => void confirm(candidate)}>Confirm device</Button>
          <Button variant="secondary" type="button" disabled={saving} onclick={() => {
            if (pairing) void pairing.reject().catch(() => {});
            else review = "";
          }}>Reject device</Button>
        </div>
      </div>
    {/if}

    <h3 class="border-t border-border pt-4 text-sm font-semibold">5. Sync with an approved device</h3>
    <p class="text-sm text-muted-foreground">For direct sync, keep Password Manager open on the other device and select Sync vault. To restore to a clean profile, sync before creating a vault. Unlock the restored vault with its existing master password.</p>
    <p class="text-sm text-muted-foreground">Removing approval does not erase copies already on the other device.</p>
    {#if peers.length}
      <ul class="grid gap-2">
        {#each peers as peer (peer.publicKey)}
          <li class="grid gap-1 rounded-md border border-border p-3">
            <strong>{labels[peer.publicKey] || "Unnamed device"}</strong>
            <code class="break-all text-sm">{fingerprint(peer.publicKey)}</code>
            <p class="text-sm text-muted-foreground">{peer.presence === "recent" ? "Seen in Room (unverified)" : peer.presence === "absent" ? "Not seen in Room" : "Presence unknown"}</p>
            <div class="flex flex-wrap gap-2">
              {#if syncMode?.kind === "direct"}
                <Button variant="secondary" type="button" disabled={application.requestingDirectSync} onclick={() => void application.syncDirect(peer.publicKey)}>Sync vault</Button>
              {/if}
              <Button variant="danger" type="button" disabled={saving} onclick={() => void remove(peer.publicKey)}>Remove device</Button>
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="text-sm text-muted-foreground">No approved devices</p>
    {/if}
    {#if failedRemoval}
      <div><Button variant="danger" type="button" disabled={saving} onclick={() => void remove(failedRemoval)}>Retry removal</Button></div>
    {/if}
  {/if}
</section>
