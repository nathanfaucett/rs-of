<script
    lang="ts"
    generics="Mode extends import('./device-sync').DeviceSyncMode"
>
    import CircleAlert from "@lucide/svelte/icons/circle-alert";
    import CircleCheck from "@lucide/svelte/icons/circle-check";
    import HardDrive from "@lucide/svelte/icons/hard-drive";
    import LoaderCircle from "@lucide/svelte/icons/loader-circle";
    import RefreshCw from "@lucide/svelte/icons/refresh-cw";
    import {
        checkSignalingUrl,
        createRoomPhrase,
        type DirectSyncSession,
        deriveRoomId,
        getBrowserPeerStore,
        type PairingInvitation,
        type PairingState,
        PeerPairing,
        pairingFragment,
        parsePairingFragment,
        watchApprovedPeers,
        watchPeerPresence,
    } from "@ofsdk/sdk";
    import QrScanner from "qr-scanner";
    import QRCode from "qrcode";
    import { onMount } from "svelte";
    import ConfirmDialog from "./ConfirmDialog.svelte";
    import {
        composeSignalingUrl,
        deviceSettingsCopy as copy,
        type DevicePeer,
        type DeviceSettingsProps,
        type DeviceSyncStatus,
        splitSignalingUrl,
        unifiedSignalingUrl,
    } from "./device-sync";
    import { Button } from "./index";
    import type { NotificationTone } from "./Notification.svelte";

    let {
        settingsPath,
        mode,
        authenticated,
        directStatus,
        directSession,
        unifiedOrigin,
        saveSettings,
        allowSync,
        roomCode,
        startNewChain,
        resetSyncChain,
        notify,
    }: DeviceSettingsProps<Mode> = $props();

    type PeerStore = Awaited<ReturnType<typeof getBrowserPeerStore>>;
    const deviceLabelPrefix = "ofsdk:device-label:";
    /** The Room phrase stays on this device. The ID alone goes to signaling. */
    const phrasePrefix = "ofsdk:room-phrase:";

    let store = $state<PeerStore>();
    let settings = $state<{ roomId: string; signalingUrl: string }>({
        roomId: "",
        signalingUrl: "",
    });
    let url = $state("");
    let username = $state("");
    let password = $state("");
    let phrase = $state("");
    let created = $state("");
    let copied = $state(false);
    let entering = $state(false);
    let newChain = $state(false);
    let resetChain = $state(false);
    let confirmRemoval = $state(false);
    let removalKey = $state("");
    let restartFrom: typeof mode;
    let link = $state("");
    let qr = $state("");
    let label = $state("");
    let pasted = $state("");
    let review = $state("");
    let failedRemoval = $state("");
    let labels = $state<Record<string, string>>({});
    let peers = $state.raw<readonly DevicePeer[]>([]);
    let pairingState = $state.raw<PairingState>();
    let pairing = $state<PeerPairing>();
    let starting = $state(false);
    let saving = $state(false);
    let cameraOpen = $state(false);
    let joining = $state(false);
    const candidate = $derived(
        pairingState?.status === "review" ? pairingState.publicKey : review,
    );
    const generated = $derived(created !== "" && phrase === created);

    let unwatchSettings: (() => void) | undefined;
    let invitePending: PairingInvitation | undefined;
    let attempt: AbortController | undefined;
    const defaultSignalingUrl = $derived(unifiedSignalingUrl(unifiedOrigin));
    /** The saved URL wins. Without one, the Node origin is the default meeting point. */
    const activeSignalingUrl = $derived(
        settings.signalingUrl || defaultSignalingUrl,
    );
    const pairReady = $derived(!!activeSignalingUrl);
    const lifetime = new AbortController();
    const field =
        "w-full rounded-md border border-border bg-background p-2 font-mono";
    /** Temporary messages go to the app's top-level popup, never to inline card text. */
    const fail = (message: string) => notify(message, "error");
    const note = (message: string, tone: NotificationTone = "info") =>
        notify(message, tone);

    function receiveLink() {
        const current = new URL(location.href);
        if (current.hash.startsWith("#of-pair-")) {
            history.replaceState(
                history.state,
                "",
                `${current.pathname}${current.search}`,
            );
            try {
                invitePending = readInvitation(current.href, settingsUrl());
                if (store) void acceptPending();
            } catch {
                fail("Invalid pairing invitation");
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
            showSignalingUrl(
                loaded.settings.signalingUrl || defaultSignalingUrl,
            );
            unwatchSettings = loaded.watchSettings((next) => {
                settings = next;
            });
            const kept = savedPhrase(loaded.settings.roomId);
            if (kept) {
                phrase = kept;
                created = kept;
            }
            await acceptPending();
        } catch {
            fail("Could not load local device settings");
        }
    }

    $effect(() => {
        const local = store;
        const selected = settings;
        const session = directSession;
        // Switch from preview presence to the session's Room after consent.
        if (
            !local ||
            (mode?.kind === "direct" && mode.roomId !== selected.roomId)
        )
            return;
        return observePresence(local, session);
    });

    function observePresence(
        local: PeerStore,
        session: DirectSyncSession | undefined,
    ) {
        const publish = (entries: readonly DevicePeer[]) => {
            peers = entries;
            labels = Object.fromEntries(
                entries.map(({ publicKey }) => [
                    publicKey,
                    deviceLabel(publicKey),
                ]),
            );
        };
        // A joined session reports the same approved devices with live Room presence.
        if (mode?.kind === "direct") {
            return session
                ? session.watch((status) => publish(status.peers))
                : watchApprovedPeers(local.approvals, undefined, publish);
        }
        if (!settings.roomId || !activeSignalingUrl)
            return watchApprovedPeers(local.approvals, undefined, publish);
        return watchPeerPresence(
            {
                signalingUrl: activeSignalingUrl,
                roomId: settings.roomId,
                identity: local.identity,
                approvals: local.approvals,
            },
            publish,
        );
    }

    function settingsUrl() {
        return new URL(settingsPath, location.href);
    }

    function isLocalHttp(url: URL): boolean {
        return (
            url.protocol === "http:" &&
            ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname)
        );
    }

    function readInvitation(value: string, settingsUrl: URL) {
        const url = new URL(value);
        if (
            url.origin !== settingsUrl.origin ||
            url.pathname.replace(/\/$/, "") !==
                settingsUrl.pathname.replace(/\/$/, "") ||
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

    function savedPhrase(roomId: string): string {
        return roomId
            ? (localStorage.getItem(`${phrasePrefix}${roomId}`) ?? "")
            : "";
    }

    function keepPhrase(roomId: string, value: string): void {
        if (roomId && value)
            localStorage.setItem(`${phrasePrefix}${roomId}`, value);
    }

    /** Leaves the bound Room and starts a new sync chain, then shows the new code. */
    async function newSyncChain(): Promise<void> {
        if (!pairReady || saving || starting || pairing) return;
        saving = true;
        try {
            const words = await startNewChain(restartFrom);
            if (words) {
                phrase = words;
                created = words;
                if (store) keepPhrase(store.settings.roomId, words);
            }
            copied = false;
            newChain = false;
        } catch (cause) {
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Could not start a new sync chain",
            );
        } finally {
            saving = false;
        }
    }

    /** Removes the Room binding; this profile can claim a Room again. */
    async function resetSyncChainNow(): Promise<void> {
        if (saving || !resetSyncChain) return;
        saving = true;
        try {
            await resetSyncChain(restartFrom);
            newChain = false;
            resetChain = false;
            note("The Room binding is removed from this browser profile.");
        } catch (cause) {
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Could not reset the sync chain",
            );
        } finally {
            saving = false;
        }
    }

    function setDeviceLabel(key: string, value: string): void {
        const storageKey = `${deviceLabelPrefix}${key}`;
        if (value.trim()) localStorage.setItem(storageKey, value.trim());
        else localStorage.removeItem(storageKey);
    }

    /** One click setup: a new private code, direct sync on, and the code on screen. */
    async function startDirectSync() {
        const local = store;
        if (!local || !pairReady || saving) return;
        saving = true;
        try {
            phrase = createRoomPhrase();
            created = phrase;
            copied = false;
            await claimRoom(local, await deriveRoomId(phrase), true);
        } catch (cause) {
            created = "";
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Could not start device sync",
            );
        } finally {
            saving = false;
        }
    }

    async function useCode() {
        const local = store;
        if (!local || !pairReady || saving) return;
        saving = true;
        try {
            created = phrase;
            copied = false;
            await claimRoom(local, await deriveRoomId(phrase));
        } catch (cause) {
            created = "";
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Could not use this sync code",
            );
        } finally {
            saving = false;
        }
    }

    /** Stores the Room and turns direct sync on. Both are defaults; only errors stop it. */
    async function claimRoom(
        local: PeerStore,
        roomId: string,
        createdHere?: true,
    ) {
        await saveSettings({
            ...local.settings,
            roomId,
            signalingUrl: activeSignalingUrl,
        });
        keepPhrase(roomId, phrase);
        await allowSync(roomId, phrase, createdHere);
    }

    async function allowDirect() {
        if (!pairReady || saving) return;
        saving = true;
        try {
            await allowSync(settings.roomId, savedPhrase(settings.roomId));
        } catch (cause) {
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Could not save sync consent",
            );
        } finally {
            saving = false;
        }
    }

    async function copyPhrase() {
        try {
            await navigator.clipboard.writeText(roomCode ?? phrase);
            copied = true;
        } catch {
            fail("Could not copy the code. Select it and copy it manually.");
        }
    }

    function showSignalingUrl(signaling: string) {
        const parts = splitSignalingUrl(signaling);
        url = parts.base;
        username = parts.username;
        password = parts.password;
    }

    async function saveUrl() {
        const local = store;
        if (!local || saving) return;
        let signaling: string;
        try {
            signaling = composeSignalingUrl(url, username, password);
        } catch (cause) {
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Enter a secure signaling URL.",
            );
            return;
        }
        saving = true;
        try {
            // The server is checked before the URL is trusted for sync and pairing.
            await checkSignalingUrl(signaling);
        } catch {
            fail(copy.signalingUnreachable);
            saving = false;
            return;
        }
        try {
            await saveSettings({ ...local.settings, signalingUrl: signaling });
            showSignalingUrl(signaling);
            note("Signaling URL saved", "success");
        } catch (cause) {
            const detail =
                cause instanceof Error && cause.message
                    ? ` ${cause.message}`
                    : "";
            fail(`Could not save signaling URL.${detail}`);
        } finally {
            saving = false;
        }
    }

    /** An opened invitation adopts the announcing device's code, then pairs. */
    async function acceptPending() {
        const pending = invitePending;
        if (!pending) return;
        const local = store;
        if (!local) return;
        invitePending = undefined;
        if (saving || starting || pairing) return;
        if (pending.publicKey === local.identity.publicKey) {
            fail(
                "This invitation is from the same browser profile. Use a different browser profile or device.",
            );
            return;
        }
        const adopted = await deriveRoomId(pending.phrase).catch(
            () => undefined,
        );
        if (adopted === undefined) {
            fail("This invitation carries an invalid sync code.");
            return;
        }
        if (settings.roomId && settings.roomId !== adopted) {
            fail("This invitation belongs to a different sync code.");
            return;
        }
        saving = true;
        try {
            try {
                await checkSignalingUrl(pending.signalingUrl);
            } catch {
                if (!lifetime.signal.aborted) fail(copy.signalingUnreachable);
                return;
            }
            if (lifetime.signal.aborted) return;
            const joinRoom = !local.settings.roomId;
            if (
                joinRoom ||
                local.settings.signalingUrl !== pending.signalingUrl
            ) {
                await saveSettings({
                    roomId: adopted,
                    signalingUrl: pending.signalingUrl,
                });
                showSignalingUrl(pending.signalingUrl);
            }
            if (joinRoom) {
                phrase = pending.phrase;
                created = pending.phrase;
                copied = false;
                keepPhrase(adopted, pending.phrase);
                await allowSync(adopted, pending.phrase);
            }
        } catch (cause) {
            fail(
                cause instanceof Error
                    ? cause.message
                    : "Could not use the sync settings from this invitation",
            );
            return;
        } finally {
            saving = false;
        }
        if (!lifetime.signal.aborted) await start(pending);
    }

    async function start(invitation?: PairingInvitation) {
        const local = store;
        if (!local || starting || pairing || (mode && !consent)) return;
        const signalingUrl = invitation?.signalingUrl ?? activeSignalingUrl;
        if (!signalingUrl) {
            fail(copy.prerequisites);
            return;
        }
        cameraOpen = false;
        label = "";
        review = "";
        joining = invitation !== undefined;
        starting = true;
        const controller = new AbortController();
        attempt = controller;
        try {
            try {
                // A Room joins on the signaling server, so prove it answers first.
                if (!invitation) await checkSignalingUrl(signalingUrl);
            } catch {
                if (!controller.signal.aborted) fail(copy.signalingUnreachable);
                return;
            }
            if (controller.signal.aborted) return;
            const options = {
                identity: local.identity,
                approvals: local.approvals,
                signal: controller.signal,
            };
            const session = invitation
                ? await PeerPairing.request(options, invitation)
                : await PeerPairing.invite({
                      ...options,
                      signalingUrl,
                      phrase: roomCode ?? phrase,
                  });
            if (controller.signal.aborted) return;
            pairing = session;
            session.watch((state) => {
                if (lifetime.signal.aborted) return;
                pairingState = state;
                switch (state.status) {
                    case "waiting":
                        return;
                    case "review":
                        link = "";
                        qr = "";
                        return;
                    case "confirming":
                    case "waiting-for-confirmation":
                        return;
                    case "complete":
                        note(
                            joining
                                ? settings.roomId
                                    ? "Device added on this device"
                                    : "Device added. Enter the same sync code on this device to start syncing."
                                : "Pairing complete",
                            "success",
                        );
                        break;
                    case "expired":
                        note(
                            "Invitation expired. Create a new invitation.",
                            "warning",
                        );
                        break;
                    case "incomplete":
                        note(
                            "Pairing incomplete. Create a new invitation.",
                            "error",
                        );
                        break;
                    case "canceled":
                        note("Pairing canceled", "info");
                        break;
                    case "rejected":
                        note("Pairing rejected", "warning");
                        break;
                }
                pairing = undefined;
                link = "";
                qr = "";
            });
            if (!invitation) {
                const details = session.invitation;
                const target = settingsUrl();
                if (
                    !details ||
                    (target.protocol !== "https:" && !isLocalHttp(target))
                )
                    throw new Error();
                target.hash = pairingFragment(details);
                const image = await QRCode.toDataURL(target.href, {
                    width: 280,
                });
                if (
                    controller.signal.aborted ||
                    pairing !== session ||
                    pairingState?.status !== "waiting"
                )
                    return;
                link = target.href;
                qr = image;
            }
        } catch {
            pairing?.cancel();
            pairing = undefined;
            if (!controller.signal.aborted)
                fail(
                    invitation
                        ? "Invitation is no longer available"
                        : "Could not create invitation",
                );
        } finally {
            starting = false;
        }
    }

    function openScanned(value: string) {
        try {
            invitePending = readInvitation(value, settingsUrl());
            cameraOpen = false;
            void acceptPending();
        } catch {
            cameraOpen = false;
            fail("Invalid pairing link for this app");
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
            { returnDetailedScanResult: true },
        );
        void reader.start().catch(() => {
            if (!active) return;
            cameraOpen = false;
            fail("Camera unavailable. Open the invitation link instead.");
        });
        return () => {
            active = false;
            reader.destroy();
        };
    }

    function reviewPasted() {
        const key = pasted.trim().toLowerCase();
        if (!/^[0-9a-f]{64}$/.test(key) || key === store?.identity.publicKey) {
            fail("Enter a different device’s 64-character public key");
            return;
        }
        label = "";
        review = key;
    }

    async function confirm(key: string) {
        const local = store;
        if (!local || saving) return;
        const session = pairing;
        saving = true;
        try {
            if (session) await session.confirm();
            else {
                await local.approvals.add(key);
                review = "";
                pasted = "";
                note("Device approved on this device only", "success");
            }
            if (label.trim() && !local.approvals.signal(key).aborted) {
                setDeviceLabel(key, label);
                labels = { ...labels, [key]: deviceLabel(key) };
            }
        } catch {
            fail(
                "Could not complete approval. Check the approved list before you retry.",
            );
        } finally {
            saving = false;
        }
    }

    async function remove(key: string) {
        const local = store;
        if (!local || saving) return;
        saving = true;
        try {
            await local.removeApproval(key);
            failedRemoval = "";
        } catch {
            failedRemoval = key;
            fail(copy.blockedRemoval);
        } finally {
            saving = false;
        }
        try {
            if (!failedRemoval) setDeviceLabel(key, "");
        } catch {
            fail("Device removed, but its local label could not be cleared.");
        }
    }

    const syncStatusText = $derived(copy.syncStatus[directStatus]);
    /** This profile's data travels in the Room only after this profile consents to it. */
    const consent = $derived(!!mode && mode.roomId === settings.roomId);
</script>

<svelte:window onhashchange={receiveLink} />

{#snippet resourceStatus(value: DeviceSyncStatus, text: string)}
    <span class="flex items-center gap-2 text-sm" role="status" title={text}>
        {#if value === "synced"}
            <CircleCheck
                class="size-4 shrink-0 text-muted-foreground"
                aria-hidden="true"
            />
        {:else if value === "error"}
            <CircleAlert
                class="size-4 shrink-0 text-destructive"
                aria-hidden="true"
            />
        {:else if value === "syncing"}
            <RefreshCw
                class="size-4 shrink-0 animate-spin text-muted-foreground"
                aria-hidden="true"
            />
        {:else if value === "connecting"}
            <LoaderCircle
                class="size-4 shrink-0 animate-spin text-muted-foreground"
                aria-hidden="true"
            />
        {:else}
            <HardDrive
                class="size-4 shrink-0 text-muted-foreground"
                aria-hidden="true"
            />
        {/if}
        {text}
    </span>
{/snippet}

{#snippet scanButton()}
    <Button
        variant="secondary"
        type="button"
        disabled={saving || starting || !!pairing || cameraOpen}
        onclick={() => (cameraOpen = true)}
    >
        {copy.scanButton}
    </Button>
{/snippet}

{#snippet codeCard()}
    {#if roomCode || (settings.roomId && generated)}
        <label class="grid gap-1 text-sm">
            {copy.joinLabel}
            <textarea
                class={field}
                readonly
                value={roomCode ?? phrase}
                rows="2"
                spellcheck="false"></textarea>
        </label>
        <div class="flex flex-wrap gap-2">
            <Button
                variant="secondary"
                type="button"
                disabled={saving}
                onclick={() => void copyPhrase()}
            >
                {copy.codeCopyButton}
            </Button>
        </div>
        <p class="text-sm text-muted-foreground">
            {copied ? copy.codeCopied : copy.codeKeepText}
            {copy.codeWarning}
        </p>
    {/if}
{/snippet}

<section class="grid gap-4" aria-label="Devices">
    <h2 class="text-lg font-semibold">Devices</h2>
    <p class="text-sm text-muted-foreground">{copy.intro}</p>
    {#if store}
        <form
            class="grid gap-2"
            onsubmit={(event) => {
                event.preventDefault();
                void saveUrl();
            }}
        >
            <label class="grid gap-1 text-sm">
                {copy.signalingLabel}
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
            <div class="grid gap-2 sm:grid-cols-2">
                <label class="grid gap-1 text-sm">
                    {copy.signalingUsernameLabel}
                    <input
                        class={field}
                        name="signaling-username"
                        autocomplete="off"
                        autocapitalize="none"
                        spellcheck="false"
                        bind:value={username}
                    />
                </label>
                <label class="grid gap-1 text-sm">
                    {copy.signalingPasswordLabel}
                    <input
                        class={field}
                        type="password"
                        name="signaling-password"
                        autocomplete="off"
                        bind:value={password}
                    />
                </label>
            </div>
            <p class="text-sm text-muted-foreground">
                {copy.signalingText}
            </p>
            <div>
                <Button
                    variant="secondary"
                    type="submit"
                    disabled={saving || starting || !!pairing}
                >
                    {copy.saveSignalingButton}
                </Button>
            </div>
        </form>
        {#if !pairReady}<p class="text-sm text-muted-foreground">
                {copy.prerequisites}
            </p>{/if}
        {#if cameraOpen}
            <video
                {@attach scanCamera}
                class="max-w-full"
                aria-label="Pairing camera"
                muted
                playsinline
            ></video>
            <div>
                <Button
                    variant="secondary"
                    type="button"
                    onclick={() => (cameraOpen = false)}
                >
                    Stop camera
                </Button>
            </div>
        {/if}
        {#if settings.roomId}
            <div class="grid gap-2 border-t border-border pt-4">
                <h3 class="text-sm font-semibold">{copy.roomHeading}</h3>
                {#if consent}
                    <p class="text-sm">Direct sync is bound to this Room.</p>
                    <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
                        {@render resourceStatus(directStatus, syncStatusText)}
                    </div>
                {:else}
                    <p class="text-sm">{copy.allowText}</p>
                    <div>
                        <Button
                            variant="secondary"
                            type="button"
                            disabled={!pairReady || saving}
                            onclick={() => void allowDirect()}
                        >
                            {copy.allowButton}
                        </Button>
                    </div>
                {/if}
                {@render codeCard()}
                <div
                    class="grid justify-items-start gap-2 border-t border-border pt-4"
                >
                    <Button
                        variant="secondary"
                        type="button"
                        disabled={!pairReady || saving || starting || !!pairing}
                        onclick={() => {
                            restartFrom = mode;
                            newChain = true;
                        }}
                    >
                        {copy.newChainButton}
                    </Button>
                    <ConfirmDialog
                        bind:open={newChain}
                        title={copy.newChainButton}
                        description={copy.newChainText}
                        confirmLabel={copy.newChainConfirm}
                        busy={saving}
                        onconfirm={() => void newSyncChain()}
                    />
                </div>
                {#if resetSyncChain}
                    <div
                        class="grid justify-items-start gap-2 border-t border-border pt-4"
                    >
                        <Button
                            variant="danger"
                            type="button"
                            disabled={saving || starting || !!pairing}
                            onclick={() => {
                                restartFrom = mode;
                                resetChain = true;
                            }}
                        >
                            {copy.resetChainButton}
                        </Button>
                        <ConfirmDialog
                            bind:open={resetChain}
                            title={copy.resetChainButton}
                            description={copy.resetChainText}
                            confirmLabel={copy.resetChainConfirm}
                            busy={saving}
                            onconfirm={() => void resetSyncChainNow()}
                        />
                    </div>
                {/if}
            </div>

            <div class="grid gap-2 border-t border-border pt-4">
                <h3 class="text-sm font-semibold">{copy.addHeading}</h3>
                <p class="text-sm text-muted-foreground">{copy.addText}</p>
                <div class="flex flex-wrap gap-2">
                    <Button
                        variant="secondary"
                        type="button"
                        disabled={!pairReady ||
                            starting ||
                            !!pairing ||
                            cameraOpen}
                        onclick={() => void start()}
                    >
                        {copy.inviteButton}
                    </Button>
                    {@render scanButton()}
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
                                if (joining)
                                    void pairing.reject().catch(() => {});
                                else pairing.cancel();
                            }}
                        >
                            {copy.cancelButton}
                        </Button>
                    {/if}
                </div>
                {#if starting || pairing}
                    <p role="status" class="text-sm text-muted-foreground">
                        {#if starting && !pairing}Connecting…
                        {:else if pairingState?.status === "waiting"}
                            {joining
                                ? "Waiting for the other device to approve"
                                : "Waiting for a pairing request"}
                        {:else if pairingState?.status === "confirming"}
                            {joining
                                ? "Approving the device on this device"
                                : "Saving the new device"}
                        {:else if pairingState?.status === "waiting-for-confirmation"}Waiting
                            for the other device to accept
                        {/if}
                    </p>
                {/if}
                {#if qr}
                    <img
                        src={qr}
                        width="280"
                        height="280"
                        alt="Pairing QR code"
                    />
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
                                    fail(
                                        "Could not copy link. Select and copy it manually.",
                                    );
                                }
                            }}
                        >
                            Copy link
                        </Button>
                    </div>
                {/if}
                {#if candidate}
                    <div class="grid gap-2 rounded-md border border-border p-3">
                        <p>
                            Compare the fingerprint with the public key shown on
                            the other device.
                        </p>
                        <code class="break-all">{fingerprint(candidate)}</code>
                        <label class="grid gap-1 text-sm">
                            Device label
                            <input
                                class={field}
                                bind:value={label}
                                maxlength="80"
                            />
                        </label>
                        <div class="flex gap-2">
                            <Button
                                variant="primary"
                                type="button"
                                disabled={saving}
                                onclick={() => void confirm(candidate)}
                            >
                                Confirm device
                            </Button>
                            <Button
                                variant="secondary"
                                type="button"
                                disabled={saving}
                                onclick={() => {
                                    if (pairing)
                                        void pairing.reject().catch(() => {});
                                    else review = "";
                                }}
                            >
                                Reject device
                            </Button>
                        </div>
                    </div>
                {/if}
                <details class="grid gap-2 rounded-md border border-border p-3">
                    <summary class="text-sm font-semibold">
                        {copy.manualHeading}
                    </summary>
                    <p class="text-sm text-muted-foreground">
                        {copy.manualText}
                    </p>
                    <label class="grid gap-1 text-sm">
                        {copy.manualKeyLabel}
                        <input
                            class={field}
                            readonly
                            value={store.identity.publicKey}
                        />
                    </label>
                    <form
                        class="grid gap-2"
                        onsubmit={(event) => {
                            event.preventDefault();
                            reviewPasted();
                        }}
                    >
                        <label class="grid gap-1 text-sm">
                            {copy.manualPasteLabel}
                            <input class={field} bind:value={pasted} required />
                        </label>
                        <div>
                            <Button
                                variant="secondary"
                                type="submit"
                                disabled={starting || !!pairing || saving}
                            >
                                Review key
                            </Button>
                        </div>
                    </form>
                </details>
            </div>

            <div class="grid gap-2 border-t border-border pt-4">
                <h3 class="text-sm font-semibold">{copy.listHeading}</h3>
                <p class="text-sm text-muted-foreground">{copy.removeText}</p>
                {#if peers.length}
                    <ul class="grid gap-2">
                        {#each peers as peer (peer.publicKey)}
                            <li
                                class="grid gap-1 rounded-md border border-border p-3"
                            >
                                <strong>
                                    {labels[peer.publicKey] || "Unnamed device"}
                                </strong>
                                <code class="break-all text-sm">
                                    {fingerprint(peer.publicKey)}
                                </code>
                                <p class="text-sm text-muted-foreground">
                                    {peer.attempt === "live"
                                        ? "Connected"
                                        : peer.presence === "recent"
                                          ? "Signaling server reports device in Room"
                                          : peer.presence === "absent"
                                            ? "Not seen in Room"
                                            : "Room presence unknown"}
                                </p>
                                {#if peer.attempt && peer.attempt !== "live"}
                                    <p class="text-sm text-muted-foreground">
                                        {peer.attempt === "opening"
                                            ? "Connecting…"
                                            : "Waiting to connect…"}
                                    </p>
                                {/if}
                                <div class="flex flex-wrap gap-2">
                                    <Button
                                        variant="danger"
                                        type="button"
                                        disabled={saving}
                                        onclick={() => {
                                            removalKey = peer.publicKey;
                                            confirmRemoval = true;
                                        }}
                                    >
                                        {copy.removeButton}
                                    </Button>
                                </div>
                            </li>
                        {/each}
                    </ul>
                {:else}
                    <p class="text-sm text-muted-foreground">
                        No approved devices
                    </p>
                {/if}
                <ConfirmDialog
                    bind:open={confirmRemoval}
                    title={copy.removeButton}
                    description={copy.removeText}
                    confirmLabel={copy.removeButton}
                    busy={saving}
                    onconfirm={() => {
                        const key = removalKey;
                        confirmRemoval = false;
                        void remove(key);
                    }}
                >
                    {#snippet details()}
                        <p class="mb-3 break-all text-sm">
                            {labels[removalKey] || fingerprint(removalKey)}
                        </p>
                    {/snippet}
                </ConfirmDialog>
                {#if failedRemoval}
                    <div>
                        <Button
                            variant="danger"
                            type="button"
                            disabled={saving}
                            onclick={() => void remove(failedRemoval)}
                        >
                            {copy.retryRemoval}
                        </Button>
                    </div>
                {/if}
            </div>
        {:else}
            <div>{@render scanButton()}</div>
            {@render codeCard()}
            <div class="grid gap-2 border-t border-border pt-4">
                <h3 class="text-sm font-semibold">{copy.roomHeading}</h3>
                <p class="text-sm text-muted-foreground">{copy.roomNewText}</p>
                {#if authenticated}<p class="text-sm">
                        {copy.roomSwitchText}
                    </p>{/if}
                {#if entering}
                    <form
                        class="grid gap-2"
                        onsubmit={(event) => {
                            event.preventDefault();
                            void useCode();
                        }}
                    >
                        <label class="grid gap-1 text-sm">
                            {copy.joinLabel}
                            <textarea
                                class={field}
                                bind:value={phrase}
                                rows="2"
                                spellcheck="false"
                                autocomplete="off"
                                required></textarea>
                        </label>
                        <div class="flex flex-wrap gap-2">
                            <Button
                                variant="primary"
                                type="submit"
                                disabled={!pairReady || saving}
                            >
                                {copy.joinSubmit}
                            </Button>
                            <Button
                                variant="secondary"
                                type="button"
                                disabled={saving}
                                onclick={() => {
                                    entering = false;
                                    phrase = "";
                                }}
                            >
                                Cancel
                            </Button>
                        </div>
                    </form>
                {:else}
                    <div class="flex flex-wrap gap-2">
                        <Button
                            variant="primary"
                            type="button"
                            disabled={!pairReady || saving}
                            onclick={() => void startDirectSync()}
                        >
                            {copy.createButton}
                        </Button>
                        <Button
                            variant="secondary"
                            type="button"
                            disabled={!pairReady || saving}
                            onclick={() => (entering = true)}
                        >
                            {copy.joinButton}
                        </Button>
                    </div>
                {/if}
            </div>
        {/if}
    {:else}
        {@render codeCard()}
    {/if}
</section>
