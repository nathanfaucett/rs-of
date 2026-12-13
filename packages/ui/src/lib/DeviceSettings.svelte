<script lang="ts" module>
	import type { DeviceSettingsProps } from "./device-sync";

	export type { DeviceSettingsCopy, DeviceSettingsProps } from "./device-sync";
	export { defaultDeviceSettingsCopy, unifiedSignalingUrl } from "./device-sync";
	export type { DeviceSettingsProps as Props };
</script>

<script lang="ts">
	import {
		createRoomPhrase,
		type DirectSyncSession,
		deriveRoomId,
		getBrowserPeerStore,
		type PairingInvitation,
		type PairingState,
		PeerPairing,
		pairingFragment,
		parsePairingFragment,
		parseSignalingUrl,
		watchApprovedPeers,
		watchPeerPresence,
	} from "@ofsdk/sdk";
	import QrScanner from "qr-scanner";
	import QRCode from "qrcode";
	import { onMount } from "svelte";
	import {
		type DevicePeer,
		type DeviceSyncStatus,
		defaultDeviceSettingsCopy,
		unifiedSignalingUrl,
	} from "./device-sync";
	import { Alert, Button } from "./index";

	let {
		settingsPath,
		mode,
		authenticated,
		directStatus,
		directSession,
		extraStatus,
		unifiedOrigin,
		copy = defaultDeviceSettingsCopy,
		saveSettings,
		allowSync,
	}: DeviceSettingsProps = $props();

	type PeerStore = Awaited<ReturnType<typeof getBrowserPeerStore>>;
	const deviceLabelPrefix = "ofsdk:device-label:";

	let store = $state<PeerStore>();
	let settings = $state<{ roomId: string; signalingUrl: string }>({
		roomId: "",
		signalingUrl: "",
	});
	let url = $state("");
	let phrase = $state("");
	let created = $state("");
	let copied = $state(false);
	let link = $state("");
	let qr = $state("");
	let label = $state("");
	let pasted = $state("");
	let review = $state("");
	let failedRemoval = $state("");
	let labels = $state<Record<string, string>>({});
	let peers = $state.raw<readonly DevicePeer[]>([]);
	let error = $state("");
	let status = $state("");
	let pairingState = $state.raw<PairingState>();
	let pairing = $state<PeerPairing>();
	let starting = $state(false);
	let saving = $state(false);
	let cameraOpen = $state(false);
	let joining = $state(false);
	const candidate = $derived(pairingState?.status === "review" ? pairingState.publicKey : review);
	const generated = $derived(created !== "" && phrase === created);
	let unwatchSettings: (() => void) | undefined;
	let invitePending: PairingInvitation | undefined;
	let attempt: AbortController | undefined;
	const defaultSignalingUrl = $derived(unifiedSignalingUrl(unifiedOrigin));
	const lifetime = new AbortController();
	const field = "w-full rounded-md border border-border bg-background p-2 font-mono";
	const rebinding = "Direct device sync is already bound to another Room.";

	function receiveLink() {
		const current = new URL(location.href);
		if (current.hash.startsWith("#of-pair-")) {
			history.replaceState(history.state, "", `${current.pathname}${current.search}`);
			try {
				invitePending = readInvitation(current.href, settingsUrl());
				if (store && settings.signalingUrl) void acceptPending();
				else status = "Save the signaling URL used by the inviting device to continue.";
			} catch {
				error = "Invalid pairing invitation";
			}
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
			url = loaded.settings.signalingUrl || defaultSignalingUrl;
			unwatchSettings = loaded.watchSettings((next) => {
				settings = next;
			});
			if (invitePending && url) await acceptPending();
			else if (invitePending)
				status = "Save the signaling URL used by the inviting device to continue.";
		} catch {
			error = "Could not load local device settings";
		}
	}

	$effect(() => {
		const local = store;
		const selected = settings;
		const session = directSession;
		// Switch from preview presence to the session's Room after consent.
		if (!local || (mode?.kind === "direct" && mode.roomId !== selected.roomId)) return;
		return observePresence(local, session);
	});

	function observePresence(local: PeerStore, session: DirectSyncSession | undefined) {
		const publish = (entries: readonly DevicePeer[]) => {
			peers = entries;
			labels = Object.fromEntries(
				entries.map(({ publicKey }) => [publicKey, deviceLabel(publicKey)])
			);
		};
		// A joined session reports the same approved devices with live Room presence.
		if (mode?.kind === "direct") {
			return session
				? session.watch((status) => publish(status.peers))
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
		return new URL(settingsPath, location.href);
	}

	function isLocalHttp(url: URL): boolean {
		return (
			url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)
		);
	}

	function readInvitation(value: string, settingsUrl: URL) {
		const url = new URL(value);
		if (
			url.origin !== settingsUrl.origin ||
			url.pathname.replace(/\/$/, "") !== settingsUrl.pathname.replace(/\/$/, "") ||
			(url.protocol !== "https:" && !isLocalHttp(url)) ||
			url.username ||
			url.password ||
			url.search
		) {
			throw new Error("Invalid pairing link for this app");
		}
		const invitation = parsePairingFragment(url.hash);
		if (!invitation) throw new Error("Invalid pairing invitation");
		return invitation;
	}

	function fingerprint(key: string) {
		return key.match(/.{1,8}/g)?.join(" ") ?? "";
	}

	function deviceLabel(key: string): string {
		return localStorage.getItem(`${deviceLabelPrefix}${key}`) ?? "";
	}

	function setDeviceLabel(key: string, value: string): void {
		const storageKey = `${deviceLabelPrefix}${key}`;
		if (value.trim()) localStorage.setItem(storageKey, value.trim());
		else localStorage.removeItem(storageKey);
	}

	function createRoom() {
		phrase = createRoomPhrase();
		created = phrase;
		copied = false;
		error = "";
	}

	async function copyPhrase() {
		try {
			await navigator.clipboard.writeText(phrase);
			copied = true;
		} catch {
			error = "Could not copy the phrase. Select it and copy it manually.";
		}
	}

	async function saveRoom() {
		const local = store;
		if (!local || saving) return;
		saving = true;
		error = "";
		try {
			const roomId = await deriveRoomId(phrase);
			await saveSettings({ ...local.settings, roomId });
			status = copy.roomSelected;
		} catch (cause) {
			error = reason(cause, ["Invalid Room phrase", rebinding], "Could not save Room");
		} finally {
			saving = false;
		}
	}

	async function allowDirect() {
		if (saving) return;
		saving = true;
		error = "";
		try {
			await allowSync(settings.roomId);
		} catch (cause) {
			error = cause instanceof Error ? cause.message : "Could not save sync consent";
		} finally {
			saving = false;
		}
	}

	async function saveUrl() {
		const local = store;
		if (!local || saving) return;
		saving = true;
		error = "";
		try {
			const server = signalingUrl(url);
			await saveSettings({ ...local.settings, signalingUrl: server });
			url = server;
			status = "Signaling URL saved";
			await acceptPending();
		} catch (cause) {
			error = reason(
				cause,
				["Enter a secure signaling URL ending in /v1/ws or /signaling/v1/ws"],
				"Could not save signaling URL"
			);
		} finally {
			saving = false;
		}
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

	/** Pairing rides on the selected private Room, so it needs one before it can start. */
	function pairingReady() {
		return !!store && !!settings.signalingUrl && !!settings.roomId;
	}

	async function start(invitation?: PairingInvitation) {
		const local = store;
		if (!local || starting || pairing) return;
		if (!pairingReady()) {
			error = copy.prerequisites;
			return;
		}
		cameraOpen = false;
		error = "";
		status = "";
		label = "";
		review = "";
		joining = invitation !== undefined;
		if (invitation?.publicKey === local.identity.publicKey) {
			error =
				"This invitation is from the same browser profile. Use a different browser profile or device.";
			return;
		}
		starting = true;
		const controller = new AbortController();
		attempt = controller;
		try {
			const options = {
				signalingUrl: settings.signalingUrl,
				roomId: settings.roomId,
				identity: local.identity,
				approvals: local.approvals,
				signal: controller.signal,
			};
			const session = invitation
				? await PeerPairing.request(options, invitation)
				: await PeerPairing.invite(options);
			if (controller.signal.aborted) return;
			pairing = session;
			session.watch((state) => {
				if (lifetime.signal.aborted) return;
				pairingState = state;
				switch (state.status) {
					case "waiting":
						status = joining
							? "Waiting for the other device to approve"
							: "Waiting for a pairing request";
						return;
					case "review":
						link = "";
						qr = "";
						status = "";
						return;
					case "confirming":
						status = joining
							? "Approving the device on this device"
							: "Saving the new device";
						return;
					case "waiting-for-confirmation":
						status = "Waiting for the other device to accept";
						return;
					case "complete":
						status = joining
							? settings.roomId
								? "Device added on this device"
								: "Device added. Enter the same Room phrase on this device to start syncing."
							: "Pairing complete";
						break;
					case "expired":
						status = "Invitation expired. Create a new invitation.";
						break;
					case "incomplete":
						status = "Pairing incomplete. Create a new invitation.";
						break;
					case "canceled":
						status = "Pairing canceled";
						break;
					case "rejected":
						status = "Pairing rejected";
						break;
				}
				pairing = undefined;
				link = "";
				qr = "";
			});
			if (!invitation) {
				const details = session.invitation;
				const target = settingsUrl();
				if (!details || (target.protocol !== "https:" && !isLocalHttp(target)))
					throw new Error();
				target.hash = pairingFragment(details);
				const image = await QRCode.toDataURL(target.href, { width: 280 });
				if (controller.signal.aborted || pairing !== session || pairingState?.status !== "waiting")
					return;
				link = target.href;
				qr = image;
			}
		} catch {
			pairing?.cancel();
			pairing = undefined;
			if (!controller.signal.aborted)
				error = invitation ? "Invitation is no longer available" : "Could not create invitation";
		} finally {
			starting = false;
		}
	}

	function openScanned(value: string) {
		try {
			void start(readInvitation(value, settingsUrl()));
		} catch {
			cameraOpen = false;
			error = "Invalid pairing link for this app";
		}
	}

	// biome-ignore lint/correctness/noUnusedVariables: Biome does not detect Svelte attachment references.
	function scanCamera(video: HTMLVideoElement) {
		let active = true;
		const reader = new QrScanner(
			video,
			({ data }) => {
				if (active) openScanned(data);
			},
			{ returnDetailedScanResult: true }
		);
		void reader.start().catch(() => {
			if (!active) return;
			cameraOpen = false;
			error = "Camera unavailable. Open the invitation link instead.";
		});
		return () => {
			active = false;
			reader.destroy();
		};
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
		} catch {
			error = "Could not complete approval. Check the approved list before you retry.";
		} finally {
			saving = false;
		}
	}

	async function remove(key: string) {
		const local = store;
		if (!local || saving) return;
		saving = true;
		error = "";
		try {
			await local.removeApproval(key);
			failedRemoval = "";
		} catch {
			failedRemoval = key;
			error = copy.blockedRemoval;
		} finally {
			saving = false;
		}
		try {
			if (!failedRemoval) setDeviceLabel(key, "");
		} catch {
			error = "Device removed, but its local label could not be cleared.";
		}
	}

	const syncStatusText = $derived(
		copy.syncStatus[directStatus as DeviceSyncStatus] ?? copy.syncStatus.idle
	);
</script>

<svelte:window onhashchange={receiveLink} />

<section class="grid gap-4" aria-label="Devices">
	<h2 class="text-lg font-semibold">Devices</h2>
	<p class="text-sm text-muted-foreground">{copy.intro}</p>
	{#if error}<Alert tone="danger">{error}</Alert>{/if}
	{#if store}
		<form
			class="grid gap-2 border-t border-border pt-4"
			onsubmit={(event) => {
				event.preventDefault();
				void saveUrl();
			}}
		>
			<h3 class="text-sm font-semibold">Signaling URL</h3>
			<label class="grid gap-1 text-sm">
				Signaling URL
				<input
					class={field}
					inputmode="url"
					name="signaling-url"
					autocomplete="off"
					spellcheck="false"
					bind:value={url}
					placeholder={defaultSignalingUrl}
					required
				/>
			</label>
			<div>
				<Button variant="secondary" type="submit" disabled={saving || starting || !!pairing}
					>Save signaling URL</Button
				>
			</div>
		</form>

		<div class="grid gap-2 border-t border-border pt-4">
			<h3 class="text-sm font-semibold">{copy.roomHeading}</h3>
			<p class="text-sm" role="status">
				{settings.roomId ? copy.roomActive : copy.roomNone}
			</p>
			<p class="text-sm text-muted-foreground">{copy.roomPrivate}</p>
			{#if settings.roomId}
				<p class="text-sm text-muted-foreground">
					{copy.roomLabel}
					<code class="break-all">{fingerprint(settings.roomId)}</code>
				</p>
			{/if}
			<form
				class="grid gap-2"
				onsubmit={(event) => {
					event.preventDefault();
					void saveRoom();
				}}
			>
				<label class="grid gap-1 text-sm">
					{copy.roomLabel} phrase
					<textarea
						class={field}
						disabled={mode?.kind === "direct"}
						bind:value={phrase}
						rows="2"
						spellcheck="false"
						autocomplete="off"
						required
					></textarea>
				</label>
				<div class="flex flex-wrap gap-2">
					<Button
						variant="secondary"
						type="button"
						disabled={mode?.kind === "direct" || starting || !!pairing}
						onclick={createRoom}>{copy.roomCreateButton}</Button
					>
					{#if generated}
						<Button variant="secondary" type="button" disabled={saving} onclick={() => void copyPhrase()}
							>{copy.roomCopyButton}</Button
						>
					{/if}
					<Button
						variant="secondary"
						type="submit"
						disabled={saving || mode?.kind === "direct" || starting || !!pairing}
						>{copy.roomJoinButton}</Button
					>
				</div>
			</form>
			{#if generated}
				<p class="text-sm text-muted-foreground">
					{copied ? copy.roomCopied : copy.roomKept} {copy.roomWarning}
				</p>
			{/if}
		</div>

		<div class="grid gap-2 border-t border-border pt-4">
			<h3 class="text-sm font-semibold">{copy.allowHeading}</h3>
			{#if mode?.kind === "direct"}
				<p class="text-sm">{copy.directBound}</p>
				<p class="text-sm" role="status">{syncStatusText}</p>
				{#if extraStatus}<p class="text-sm" role="status">{extraStatus.text}</p>{/if}
			{:else if mode?.kind === "storage" || authenticated}
				<p class="text-sm">{copy.serverUnavailable}</p>
			{:else}
				<p class="text-sm">{copy.allowText}</p>
				{#if !settings.roomId || !settings.signalingUrl}<p class="text-sm text-muted-foreground">
						{copy.prerequisites}
					</p>{/if}
				<div>
					<Button
						variant="secondary"
						type="button"
						disabled={saving || !settings.roomId || !settings.signalingUrl}
						onclick={() => void allowDirect()}>{copy.allowButton}</Button
					>
				</div>
			{/if}
		</div>

		<div class="grid gap-2 border-t border-border pt-4">
			<h3 class="text-sm font-semibold">{copy.addHeading}</h3>
			<p class="text-sm text-muted-foreground">{copy.addText}</p>
			{#if !settings.signalingUrl || !settings.roomId}<p class="text-sm text-muted-foreground">
					{copy.prerequisites}
				</p>{/if}
			<div class="flex flex-wrap gap-2">
				<Button
					variant="secondary"
					type="button"
					disabled={!pairingReady() || starting || !!pairing || cameraOpen}
					onclick={() => void start()}>{copy.inviteButton}</Button
				>
				<Button
					variant="secondary"
					type="button"
					disabled={!pairingReady() || starting || !!pairing || cameraOpen}
					onclick={() => {
						error = "";
						cameraOpen = true;
					}}>{copy.scanButton}</Button
				>
				{#if starting || pairing}
					<Button
						variant="secondary"
						type="button"
						disabled={saving}
						onclick={() => {
							// Ending the Room exchange also closes it, so only a pending join is aborted.
							if (!pairing) {
								attempt?.abort();
								return;
							}
							// A waiting joining device tells the announcing device that it declines.
							if (joining) void pairing.reject().catch(() => {});
							else pairing.cancel();
						}}>{copy.cancelButton}</Button
					>
				{/if}
			</div>
			{#if cameraOpen}
				<video {@attach scanCamera} class="max-w-full" aria-label="Pairing camera" muted playsinline
				></video>
				<div>
					<Button variant="secondary" type="button" onclick={() => (cameraOpen = false)}
						>Stop camera</Button
					>
				</div>
			{/if}
			{#if qr}
				<img src={qr} width="280" height="280" alt="Pairing QR code" />
				<label class="grid gap-1 text-sm">
					Invitation link
					<input class={field} readonly value={link} />
				</label>
				<div>
					<Button
						variant="secondary"
						type="button"
						onclick={async () => {
							try {
								await navigator.clipboard.writeText(link);
							} catch {
								error = "Could not copy link. Select and copy it manually.";
							}
						}}>Copy link</Button
					>
				</div>
			{/if}
			<form
				class="grid gap-2 rounded-md border border-border p-3"
				onsubmit={(event) => {
					event.preventDefault();
					reviewPasted();
				}}
			>
				<h4 class="text-sm font-semibold">{copy.manualHeading}</h4>
				<p class="text-sm text-muted-foreground">{copy.manualText}</p>
				<label class="grid gap-1 text-sm">
					{copy.manualKeyLabel}
					<input class={field} readonly value={store.identity.publicKey} />
				</label>
				<label class="grid gap-1 text-sm">
					{copy.manualPasteLabel}
					<input class={field} bind:value={pasted} required />
				</label>
				<div>
					<Button variant="secondary" type="submit" disabled={starting || !!pairing || saving}
						>Review key</Button
					>
				</div>
			</form>
			{#if candidate}
				<div class="grid gap-2 rounded-md border border-border p-3">
					<p>Compare the fingerprint with the public key shown on the other device.</p>
					<code class="break-all">{fingerprint(candidate)}</code>
					<label class="grid gap-1 text-sm">
						Device label
						<input class={field} bind:value={label} maxlength="80" />
					</label>
					<div class="flex gap-2">
						<Button
							variant="primary"
							type="button"
							disabled={saving}
							onclick={() => void confirm(candidate)}>Confirm device</Button
						>
						<Button
							variant="secondary"
							type="button"
							disabled={saving}
							onclick={() => {
								if (pairing) void pairing.reject().catch(() => {});
								else review = "";
							}}>Reject device</Button
						>
					</div>
				</div>
			{/if}
			{#if status}<p class="text-sm" role="status">{status}</p>{/if}
		</div>

		<div class="grid gap-2 border-t border-border pt-4">
			<h3 class="text-sm font-semibold">{copy.listHeading}</h3>
			<p class="text-sm text-muted-foreground">{copy.listAutoText}</p>
			<p class="text-sm text-muted-foreground">{copy.removeText}</p>
			{#if peers.length}
				<ul class="grid gap-2">
					{#each peers as peer (peer.publicKey)}
						<li class="grid gap-1 rounded-md border border-border p-3">
							<strong>{labels[peer.publicKey] || "Unnamed device"}</strong>
							<code class="break-all text-sm">{fingerprint(peer.publicKey)}</code>
							<p class="text-sm text-muted-foreground">
								{peer.presence === "recent"
									? "Seen in Room (unverified)"
									: peer.presence === "absent"
										? "Not seen in Room"
										: "Presence unknown"}
								{#if peer.attempt === "live"} · Connected{/if}
							</p>
							{#if peer.attempt && peer.attempt !== "live"}
								<p class="text-sm text-muted-foreground">
									{peer.attempt === "opening" ? "Connecting…" : "Waiting to connect…"}
								</p>
							{/if}
							<div class="flex flex-wrap gap-2">
								<Button
									variant="danger"
									type="button"
									disabled={saving}
									onclick={() => void remove(peer.publicKey)}>{copy.removeButton}</Button
								>
							</div>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="text-sm text-muted-foreground">No approved devices</p>
			{/if}
			{#if failedRemoval}
				<div>
					<Button
						variant="danger"
						type="button"
						disabled={saving}
						onclick={() => void remove(failedRemoval)}>{copy.retryRemoval}</Button
					>
				</div>
			{/if}
		</div>
	{/if}
</section>
