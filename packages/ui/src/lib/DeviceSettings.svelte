<script lang="ts">
    import ChevronDown from "@lucide/svelte/icons/chevron-down";
    import CircleAlert from "@lucide/svelte/icons/circle-alert";
    import CircleCheck from "@lucide/svelte/icons/circle-check";
    import HardDrive from "@lucide/svelte/icons/hard-drive";
    import LoaderCircle from "@lucide/svelte/icons/loader-circle";
    import DevicesIcon from "@lucide/svelte/icons/monitor-smartphone";
    import RefreshCw from "@lucide/svelte/icons/refresh-cw";
    import {
        type DeviceSyncStatus,
        type PairingInvitation,
        type PairingState,
        type PeerPairing,
        pairingQuery,
        pairingQueryKey,
        parsePairingQuery,
    } from "@ofsdk/sdk";
    import QrScanner from "qr-scanner";
    import QRCode from "qrcode";
    import { onMount, tick, untrack } from "svelte";
    import ConfirmDialog from "./ConfirmDialog.svelte";
    import {
        composeSignalingUrl,
        type DeviceSettingsProps,
        splitSignalingUrl,
        suggestedDeviceName,
    } from "./device-sync";
    import { Button } from "./index";
    import type { NotificationTone } from "./Notification.svelte";

    let {
        sync,
        settingsPath,
        serverSyncNotice,
        details,
        notify,
    }: DeviceSettingsProps = $props();

    let status = $state.raw<DeviceSyncStatus>();
    let deviceId = $state("");
    let url = $state("");
    let username = $state("");
    let password = $state("");
    let phrase = $state("");
    let copied = $state(false);
    let entering = $state(false);
    let newChain = $state(false);
    let resetChain = $state(false);
    let confirmRemoval = $state(false);
    let removalKey = $state("");
    /** The binding shown when the User asked to replace or remove it. */
    let changeFrom = "";
    let link = $state("");
    let qr = $state("");
    let label = $state("");
    let pasted = $state("");
    let review = $state("");
    let failedRemoval = $state("");
    let labelVersion = $state(0);
    let pairingState = $state.raw<PairingState>();
    let pairing = $state<PeerPairing>();
    let starting = $state(false);
    let saving = $state(false);
    let cameraOpen = $state(false);
    let joining = $state(false);
    let updateCode = $state(false);
    let resolveUpdate: ((confirmed: boolean) => void) | undefined;
    let invitePending: PairingInvitation | undefined;
    let attempt: AbortController | undefined;
    let verifiedSignalingUrl = $state("");
    let signalingError = $state("");
    let signalingCheck = $state(0);
    let advancedConnection = $state(false);

    const ready = $derived(
        status !== undefined &&
            status.state !== "loading" &&
            (status.state !== "error" || status.room !== undefined),
    );
    const room = $derived(status?.room);
    const peers = $derived(status?.devices ?? []);
    const signalingUrl = $derived(status?.signalingUrl ?? "");
    const labels = $derived.by(() => {
        void labelVersion;
        return Object.fromEntries(
            peers.map(({ publicKey }) => [publicKey, deviceLabel(publicKey)]),
        );
    });
    const candidate = $derived(
        pairingState?.status === "review" ? pairingState.publicKey : review,
    );
    const pairReady = $derived(
        signalingUrl !== "" && signalingUrl === verifiedSignalingUrl,
    );
    const missingSignalingMessage =
        "No connection server is set. Enter the address from your provider, or scan an invite from your other device.";
    const unreachableSignalingMessage =
        "The signaling server did not answer. Rooms meet there, so check the URL and the server, then retry.";
    const unreachableDefaultMessage =
        "The connection server did not answer. Check your internet connection, then retry. Local data is still available.";
    const lifetime = new AbortController();
    const field =
        "w-full rounded-md border border-border bg-background p-2 font-mono";
    /** Temporary messages go to the app's top-level popup, never to inline card text. */
    const fail = (message: string) => notify(message, "error");
    const failWith = (cause: unknown, fallback: string) =>
        fail(cause instanceof Error && cause.message ? cause.message : fallback);
    const note = (message: string, tone: NotificationTone = "info") =>
        notify(message, tone);

    function answerUpdate(confirmed: boolean) {
        resolveUpdate?.(confirmed);
        resolveUpdate = undefined;
        updateCode = false;
    }

    function receiveLink() {
        const current = new URL(location.href);
        if (current.searchParams.has(pairingQueryKey)) {
            const clean = new URL(current);
            clean.searchParams.delete(pairingQueryKey);
            clean.searchParams.delete("signaling");
            history.replaceState(history.state, "", clean);
            try {
                invitePending = readInvitation(current.href, settingsUrl());
                if (ready) void acceptPending();
            } catch {
                fail("Invalid pairing invitation");
            }
        }
    }

    onMount(() => {
        receiveLink();
        return () => {
            answerUpdate(false);
            lifetime.abort();
            attempt?.abort();
        };
    });

    $effect(() =>
        sync.watch((next) => {
            status = next;
        }),
    );

    $effect(() => {
        if (!ready) return;
        void sync.deviceId().then(
            (id) => {
                deviceId = id;
            },
            () => fail("Could not load local device settings"),
        );
        untrack(() => void acceptPending());
    });

    $effect(() => {
        if (signalingUrl) showSignalingUrl(signalingUrl);
    });

    $effect(() => {
        const configured = signalingUrl;
        void signalingCheck;
        if (!ready) return;
        if (!configured) {
            signalingError = missingSignalingMessage;
            advancedConnection = true;
            return;
        }
        if (configured === untrack(() => verifiedSignalingUrl)) return;
        let current = true;
        signalingError = "";
        void sync.checkSignaling(configured).then(
            () => {
                if (current) verifiedSignalingUrl = configured;
            },
            () => {
                if (current) reportUnreachable();
            },
        );
        return () => {
            current = false;
        };
    });

    /** The User never has to look at the default server's address. */
    function reportUnreachable() {
        verifiedSignalingUrl = "";
        if (status?.defaultSignaling) signalingError = unreachableDefaultMessage;
        else {
            signalingError = unreachableSignalingMessage;
            advancedConnection = true;
        }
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
            url.password
        ) {
            throw new Error("Invalid pairing link for this app");
        }
        const invitation = parsePairingQuery(url.searchParams);
        if (!invitation) throw new Error("Invalid pairing invitation");
        return invitation;
    }

    function fingerprint(key: string) {
        return key.match(/.{1,8}/g)?.join(" ") ?? "";
    }

    function labelKey(key: string): string {
        return `${sync.appId}.device-label.${key}`;
    }

    function deviceLabel(key: string): string {
        return localStorage.getItem(labelKey(key)) ?? "";
    }

    function setDeviceLabel(key: string, value: string): void {
        if (value.trim()) localStorage.setItem(labelKey(key), value.trim());
        else localStorage.removeItem(labelKey(key));
        labelVersion += 1;
    }

    /** Runs one binding change at a time and reports its error. */
    async function change(run: () => Promise<unknown>, fallback: string) {
        if (saving) return false;
        saving = true;
        try {
            await run();
            return true;
        } catch (cause) {
            failWith(cause, fallback);
            return false;
        } finally {
            saving = false;
        }
    }

    const roomDetails = $derived(details === undefined ? {} : { details });

    /** Leaves the bound Room and starts a new sync chain, then shows the new code. */
    async function newSyncChain(): Promise<void> {
        if (!pairReady || starting || pairing) return;
        copied = false;
        if (
            await change(
                () => sync.createRoom({ ...roomDetails, replace: changeFrom }),
                "Could not start a new sync chain",
            )
        )
            newChain = false;
    }

    /** Removes the Room binding; this profile can claim a Room again. */
    async function resetSyncChainNow(): Promise<void> {
        if (
            await change(
                () => sync.leaveRoom(changeFrom),
                "Could not reset the sync chain",
            )
        ) {
            resetChain = false;
            note("The Room binding is removed from this browser profile.");
        }
    }

    /** One click setup: a new private code, direct sync on, and the code on screen. */
    async function startDirectSync(invite = false) {
        if (!pairReady) return;
        copied = false;
        const created = await change(
            () => sync.createRoom(roomDetails),
            "Could not start device sync",
        );
        if (created && invite) {
            await tick();
            await start();
        }
    }

    async function useCode() {
        if (!pairReady) return;
        copied = false;
        if (
            await change(
                () => sync.joinRoom(phrase, roomDetails),
                "Could not use this sync code",
            )
        ) {
            phrase = "";
            entering = false;
        }
    }

    async function copyPhrase() {
        try {
            await navigator.clipboard.writeText(room?.phrase ?? "");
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
        let signaling: string;
        try {
            signaling = composeSignalingUrl(url, username, password);
        } catch (cause) {
            failWith(cause, "Enter a secure signaling URL.");
            return;
        }
        if (
            await change(
                () => sync.useSignalingServer(signaling),
                "Could not save signaling URL.",
            )
        )
            note("Signaling URL saved", "success");
    }

    async function useDefaultServer() {
        if (
            await change(
                () => sync.useSignalingServer(),
                "Could not use the default server.",
            )
        )
            note("This device uses the default server", "success");
    }

    /** Start pairing without changing the current sync chain. */
    async function acceptPending() {
        const pending = invitePending;
        if (!pending) return;
        invitePending = undefined;
        if (saving || starting || pairing) return;
        if (pending.publicKey === (await sync.deviceId())) {
            fail(
                "This invitation is from the same browser profile. Use a different browser profile or device.",
            );
            return;
        }
        await start(pending);
    }

    function confirmReplace(): Promise<boolean> {
        return new Promise((resolve) => {
            resolveUpdate = resolve;
            updateCode = true;
        });
    }

    async function start(invitation?: PairingInvitation) {
        if (starting || pairing || (!invitation && !pairReady)) return;
        cameraOpen = false;
        label = "";
        review = "";
        joining = invitation !== undefined;
        starting = true;
        const controller = new AbortController();
        attempt = controller;
        try {
            try {
                // Pairing meets on the signaling server, so prove it answers first.
                await sync.checkSignaling(
                    invitation?.signalingUrl ?? signalingUrl,
                );
            } catch {
                if (!controller.signal.aborted) {
                    if (!invitation) reportUnreachable();
                    fail(unreachableSignalingMessage);
                }
                return;
            }
            if (controller.signal.aborted) return;
            const options = {
                deviceName: suggestedDeviceName(
                    navigator.userAgent,
                    navigator.maxTouchPoints,
                ),
                signal: controller.signal,
            };
            const session = invitation
                ? await sync.accept(invitation, {
                      ...options,
                      ...roomDetails,
                      confirmReplace,
                  })
                : await sync.invite(options);
            if (controller.signal.aborted) return;
            pairing = session;
            session.watch((state) => {
                if (lifetime.signal.aborted) return;
                pairingState = state;
                switch (state.status) {
                    case "waiting":
                        return;
                    case "review":
                        label =
                            deviceLabel(state.publicKey) || state.deviceName;
                        link = "";
                        qr = "";
                        return;
                    case "confirming":
                    case "waiting-for-confirmation":
                        return;
                    case "complete": {
                        const name = joining
                            ? deviceLabel(state.publicKey) || state.deviceName
                            : label.trim();
                        if (name) {
                            try {
                                setDeviceLabel(state.publicKey, name);
                            } catch {
                                fail(
                                    "Device added, but its name could not be saved.",
                                );
                            }
                        }
                        note(
                            joining
                                ? "Device added on this device"
                                : "Pairing complete",
                            "success",
                        );
                        break;
                    }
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
                answerUpdate(false);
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
                target.search = pairingQuery(details).toString();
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
        if (!/^[0-9a-f]{64}$/.test(key) || key === deviceId) {
            fail("Enter a different device’s 64-character public key");
            return;
        }
        label = "";
        review = key;
    }

    async function confirm(key: string) {
        if (saving) return;
        const session = pairing;
        saving = true;
        try {
            if (session) await session.confirm();
            else {
                await sync.approveDevice(key);
                review = "";
                pasted = "";
                if (label.trim()) setDeviceLabel(key, label);
                note("Device key confirmed", "success");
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
        if (saving) return;
        saving = true;
        try {
            await sync.removeDevice(key);
            failedRemoval = "";
        } catch {
            failedRemoval = key;
            fail("Device is blocked here. Retry removal to save it.");
        } finally {
            saving = false;
        }
        try {
            if (!failedRemoval) setDeviceLabel(key, "");
        } catch {
            fail("Device removed, but its local label could not be cleared.");
        }
    }

    const syncStatusText = $derived(
        {
            loading: "Loading…",
            off: "Device sync is off",
            idle: "Waiting for your other devices",
            connecting: "Connecting to your Room…",
            signaling:
                "The signaling server is not reachable. Rooms need it, so device sync waits for it. Local data is still available.",
            blocked:
                "Your devices found each other, but their networks did not let them connect. Put both devices on the same network and retry. Local data is still available.",
            syncing: "Synchronizing…",
            synced: "Direct sync complete",
            error: "Direct sync needs attention. Local data is still available.",
        }[status?.state ?? "loading"],
    );
</script>

<svelte:window onpopstate={receiveLink} />

<ConfirmDialog
    bind:open={updateCode}
    title="Update sync code?"
    description="This browser already uses a different 12-word sync code. Update the code to join the inviting device’s sync chain. Devices in the previous chain will stop syncing with this browser. No local data is erased."
    confirmLabel="Update sync code"
    onconfirm={() => answerUpdate(true)}
    onclose={() => answerUpdate(false)}
/>

{#snippet resourceStatus(value: DeviceSyncStatus["state"] | undefined, text: string)}
    <span class="flex items-center gap-2 text-sm" role="status" title={text}>
        {#if value === "synced"}
            <CircleCheck
                class="size-4 shrink-0 text-muted-foreground"
                aria-hidden="true"
            />
        {:else if value === "error" || value === "signaling" || value === "blocked"}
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
        Scan invitation
    </Button>
{/snippet}

{#snippet codeCard()}
    {#if room}
        <label class="grid gap-1 text-sm">
            Sync code
            <textarea
                class={field}
                readonly
                value={room.phrase}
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
                Copy code
            </Button>
        </div>
        <p class="text-sm text-muted-foreground">
            {copied
                ? "Code copied."
                : "Use this code to join the Room on another device."}
            Keep it private. It is not your data password.
        </p>
    {/if}
{/snippet}

<section class="grid gap-4" aria-label="Devices">
    <h2 class="text-lg font-semibold">Sync with your devices</h2>
    <p class="text-sm text-muted-foreground">
        Sync automatically when both devices have the app open. No sign-in
        needed.
    </p>
    {#if ready}
        {#if serverSyncNotice}<p class="text-sm">{serverSyncNotice}</p>{/if}
        <p class="text-sm text-muted-foreground">Adding a device lets it sync all app data with every device in this group. Any member can add or remove devices.</p>
        {#if !room}
            <div class="flex flex-wrap gap-2">
                <Button
                    type="button"
                    disabled={!pairReady ||
                        saving ||
                        starting ||
                        !!pairing ||
                        cameraOpen}
                    onclick={() => void startDirectSync(true)}
                >
                    {saving || starting
                        ? "Preparing invitation…"
                        : "Add a device"}
                </Button>
                {@render scanButton()}
            </div>
        {/if}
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
                }}
            >
                Cancel pairing
            </Button>
            <p role="status" class="text-sm text-muted-foreground">
                {#if starting && !pairing}Connecting…
                {:else if pairingState?.status === "waiting"}
                    {joining
                        ? "On your other device, check the device code and select Confirm device."
                        : "Open this invite on your other device."}
                {:else if pairingState?.status === "confirming"}
                    {joining
                        ? "Approving the device on this device"
                        : "Saving the new device"}
                {:else if pairingState?.status === "waiting-for-confirmation"}Waiting
                    for the other device to accept
                {/if}
            </p>
        {/if}
        {#if joining && pairingState?.status === "waiting"}
            <p class="break-all text-sm">
                Device code: <code>
                    {fingerprint(deviceId)}
                </code>
            </p>
        {/if}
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
        {#if room}
            <p class="text-sm">Device sync is on.</p>
            {@render resourceStatus(status?.state, syncStatusText)}
            {#if status?.state === "error" || status?.state === "blocked"}
                <div>
                    <Button
                        variant="secondary"
                        type="button"
                        onclick={() => sync.refresh()}
                    >
                        Retry device sync
                    </Button>
                </div>
            {/if}
            <details>
                <summary class="cursor-pointer text-sm font-medium">
                    Sync code and reset options
                </summary>
                {@render codeCard()}
                <div
                    class="grid justify-items-start gap-2 border-t border-border pt-4"
                >
                    <Button
                        variant="secondary"
                        type="button"
                        disabled={!pairReady || saving || starting || !!pairing}
                        onclick={() => {
                            changeFrom = room?.revision ?? "";
                            newChain = true;
                        }}
                    >
                        Start a new sync chain
                    </Button>
                    <ConfirmDialog
                        bind:open={newChain}
                        title="Start a new sync chain"
                        description="Sync moves to a new Room. Devices in the old Room stop syncing with this profile. No data is erased."
                        confirmLabel="Start the new sync chain"
                        busy={saving}
                        onconfirm={() => void newSyncChain()}
                    />
                </div>
                <div
                    class="grid justify-items-start gap-2 border-t border-border pt-4"
                >
                    <Button
                        variant="destructive"
                        type="button"
                        disabled={saving || starting || !!pairing}
                        onclick={() => {
                            changeFrom = room?.revision ?? "";
                            resetChain = true;
                        }}
                    >
                        Turn off device sync
                    </Button>
                    <ConfirmDialog
                        bind:open={resetChain}
                        title="Turn off device sync"
                        description="This removes the Room binding from this browser profile. You can create a Room or join one with a sync code again. Data on every device, including this one, stays as it is."
                        confirmLabel="Turn off device sync"
                        busy={saving}
                        onconfirm={() => void resetSyncChainNow()}
                    />
                </div>
            </details>

            <div class="grid gap-2">
                <div class="flex flex-wrap gap-2">
                    <Button
                        variant="default"
                        type="button"
                        disabled={!pairReady ||
                            starting ||
                            !!pairing ||
                            cameraOpen}
                        onclick={() => void start()}
                    >
                        Add a device
                    </Button>
                    {@render scanButton()}
                </div>
                {#if qr}
                    <p class="text-sm">
                        On your other device, scan this QR code or open the
                        invite link. This device sends the sync code after you
                        confirm the other device. Keep the invite private. It
                        expires in 5 minutes.
                    </p>
                    <img
                        src={qr}
                        class="h-auto max-w-full"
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
                            Copy invite link
                        </Button>
                    </div>
                {/if}
                {#if candidate}
                    <div class="grid gap-2 rounded-md border border-border p-3">
                        <p>
                            Make sure this device code matches the code on your
                            other device before you approve it.
                        </p>
                        <code class="break-all">{fingerprint(candidate)}</code>
                        <label class="grid gap-1 text-sm">
                            Device name (optional)
                            <input
                                class={field}
                                bind:value={label}
                                maxlength="80"
                                placeholder="Example: My phone…"
                                autocomplete="off"
                            />
                        </label>
                        <div class="flex flex-wrap gap-2">
                            <Button
                                variant="default"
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
            </div>

            <div class="grid gap-2 border-t border-border pt-4">
                <h3 class="text-sm font-semibold">Your other devices</h3>
                {#if peers.length}
                    <ul
                        class="divide-y divide-border overflow-hidden rounded-lg border border-border"
                    >
                        {#each peers as peer (peer.publicKey)}
                            <li>
                                <details class="group/device">
                                    <summary
                                        class="flex cursor-pointer list-none items-center gap-3 px-3 py-2.5 hover:bg-muted/50 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring [&::-webkit-details-marker]:hidden"
                                    >
                                        <span
                                            class="grid size-9 shrink-0 place-items-center rounded-md bg-muted text-muted-foreground"
                                        >
                                            <DevicesIcon
                                                class="size-4"
                                                aria-hidden="true"
                                            />
                                        </span>
                                        <span
                                            class="grid min-w-0 flex-1 gap-0.5"
                                        >
                                            <strong
                                                class="break-words text-sm font-medium"
                                            >
                                                {labels[peer.publicKey] ||
                                                    "Unnamed device"}
                                            </strong>
                                            <span
                                                class="text-xs text-muted-foreground"
                                            >
                                                {peer.attempt === "live"
                                                    ? "Connected"
                                                    : peer.blocked
                                                      ? "Could not connect over this network"
                                                    : peer.presence === "recent"
                                                      ? "Seen recently"
                                                      : "Waiting for this device"}
                                            </span>
                                        </span>
                                        <span
                                            class="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground"
                                        >
                                            <span>Device options</span>
                                            <ChevronDown
                                                class="size-3.5 group-open/device:rotate-180"
                                                aria-hidden="true"
                                            />
                                        </span>
                                    </summary>
                                    <div
                                        class="grid justify-items-start gap-2 border-t border-border bg-muted/30 px-3 py-3"
                                    >
                                        <form
                                            class="my-2 flex flex-wrap items-end gap-2"
                                            onsubmit={(event) => {
                                                event.preventDefault();
                                                const name = new FormData(
                                                    event.currentTarget,
                                                ).get("device-name");
                                                if (typeof name !== "string")
                                                    return;
                                                try {
                                                    setDeviceLabel(
                                                        peer.publicKey,
                                                        name,
                                                    );
                                                    note(
                                                        "Device name saved",
                                                        "success",
                                                    );
                                                } catch {
                                                    fail(
                                                        "Could not save the device name. Try again.",
                                                    );
                                                }
                                            }}
                                        >
                                            <label class="grid gap-1 text-sm">
                                                Device name
                                                <input
                                                    class={field}
                                                    name="device-name"
                                                    value={labels[
                                                        peer.publicKey
                                                    ]}
                                                    maxlength="80"
                                                    autocomplete="off"
                                                />
                                            </label>
                                            <Button
                                                variant="secondary"
                                                type="submit"
                                            >
                                                Save name
                                            </Button>
                                        </form>
                                        <p class="mb-2 break-all text-sm">
                                            Device code: {fingerprint(
                                                peer.publicKey,
                                            )}
                                        </p>
                                        <Button
                                            variant="destructive"
                                            type="button"
                                            disabled={saving}
                                            onclick={() => {
                                                removalKey = peer.publicKey;
                                                confirmRemoval = true;
                                            }}
                                        >
                                            Remove device
                                        </Button>
                                    </div>
                                </details>
                            </li>
                        {/each}
                    </ul>
                {:else}
                    <p
                        class="rounded-lg border border-dashed border-border px-3 py-4 text-sm text-muted-foreground"
                    >
                        No devices added yet
                    </p>
                {/if}
                <ConfirmDialog
                    bind:open={confirmRemoval}
                    title="Remove device"
                    description="This device keeps its data. Other members stop syncing with it when they learn of the removal. Offline members may still sync with it until then."
                    confirmLabel="Remove device"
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
                            variant="destructive"
                            type="button"
                            disabled={saving}
                            onclick={() => void remove(failedRemoval)}
                        >
                            Retry removal
                        </Button>
                    </div>
                {/if}
            </div>
        {:else}
            <details>
                <summary class="cursor-pointer text-sm font-medium">
                    Use a sync code instead
                </summary>
                <p class="my-2 text-sm text-muted-foreground">
                    Create a new Room for your devices, or join a Room with the
                    12-word code from one of your devices.
                </p>
                {#if entering}
                    <form
                        class="grid gap-2"
                        onsubmit={(event) => {
                            event.preventDefault();
                            void useCode();
                        }}
                    >
                        <label class="grid gap-1 text-sm">
                            Sync code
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
                                variant="default"
                                type="submit"
                                disabled={!pairReady || saving}
                            >
                                Join this room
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
                            variant="default"
                            type="button"
                            disabled={!pairReady || saving}
                            onclick={() => void startDirectSync()}
                        >
                            Create a new room
                        </Button>
                        <Button
                            variant="secondary"
                            type="button"
                            disabled={!pairReady || saving}
                            onclick={() => (entering = true)}
                        >
                            I have a sync code
                        </Button>
                    </div>
                {/if}
            </details>
        {/if}
        <details bind:open={advancedConnection}>
            <summary class="cursor-pointer text-sm font-medium">
                Advanced connection settings
            </summary>
            <form
                class="grid gap-2"
                onsubmit={(event) => {
                    event.preventDefault();
                    void saveUrl();
                }}
            >
                <label class="grid gap-1 text-sm">
                    Signaling URL
                    <input
                        class={field}
                        inputmode="url"
                        name="signaling-url"
                        autocomplete="off"
                        spellcheck="false"
                        bind:value={url}
                        placeholder="wss://signal.example.com"
                        required
                    />
                </label>
                <div class="grid gap-2 sm:grid-cols-2">
                    <label class="grid gap-1 text-sm">
                        Username (optional)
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
                        Password (optional)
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
                    Your devices meet here. Enter the signaling service base
                    URL, including its mount path if it has one. Use
                    wss://node.example.com/signaling for Unified or
                    wss://signal.example.com for standalone. The URL and
                    credentials are saved in this browser profile. Devices in
                    one Room must use the same server.
                </p>
                <div class="flex flex-wrap gap-2">
                    <Button
                        variant="secondary"
                        type="submit"
                        disabled={saving || starting || !!pairing}
                    >
                        Save signaling URL
                    </Button>
                    {#if status && !status.defaultSignaling}
                        <Button
                            variant="secondary"
                            type="button"
                            disabled={saving || starting || !!pairing}
                            onclick={() => void useDefaultServer()}
                        >
                            Use default server
                        </Button>
                    {/if}
                </div>
            </form>
            {#if room}
                <details class="mt-3 border-t border-border pt-3">
                    <summary class="text-sm font-semibold">
                        Manual device approval
                    </summary>
                    <p class="text-sm text-muted-foreground">
                        Compare keys on both devices. A new member can sync with
                        every device in the group.
                    </p>
                    <label class="grid gap-1 text-sm">
                        This device’s public key
                        <input
                            class={field}
                            readonly
                            value={deviceId}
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
                            Paste public key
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
            {/if}
        </details>
        {#if signalingError}
            <p role="status" class="text-sm text-muted-foreground">
                {signalingError}
            </p>
            {#if signalingUrl}
                <div>
                    <Button
                        variant="secondary"
                        type="button"
                        onclick={() => (signalingCheck += 1)}
                    >
                        Retry connection
                    </Button>
                </div>
            {/if}
        {/if}
    {:else if status?.error}
        <p role="status" class="text-sm text-muted-foreground">
            {status.error.message}
        </p>
        <div>
            <Button
                variant="secondary"
                type="button"
                onclick={() => sync.refresh()}
            >
                Retry device sync
            </Button>
        </div>
    {/if}
</section>
