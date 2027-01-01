<script lang="ts">
    import type { OidcClient } from "@ofsdk/oidc-client";
    import { Alert, Button, Card, FormField, Input, Page, PageHeader } from "@ofsdk/ui";

    import { onMount } from "svelte";
    import { replaceState } from "$app/navigation";
    import { resolve } from "$app/paths";
    import { clearNodeSetupCode, nodeSetupCode, unifiedNode } from "$lib/common/state/nodeSetup";
    import { type JoinIntent, type JoinView, joinAction, joinClient, joinStatus, signInForUnifiedJoin } from "./joinApi";

    const storageKey = "management.join";
    const fields: [keyof JoinIntent, string][] = [
        ["issuer", "Installation issuer"],
        ["device", "Device API"],
        ["storage", "Storage API"],
        ["clientId", "Join OAuth client ID"],
        ["application", "Join Application URI"],
        ["acceptingPublicKey", "Accepting Device public key"],
        ["name", "Joining Device name"],
        ["address", "Joining Device address"],
    ];
    const input = $state<JoinIntent>({
        issuer: "", device: "", storage: "", clientId: "", application: "",
        acceptingPublicKey: "", name: "", address: "",
    });
    const node = unifiedNode();
    let helper = $state(node ?? "");
    let installation = $state("");
    let username = $state("");
    let password = $state("");
    let trusted = $state(false);
    let code = $state("");
    let usingHandoff = $state(false);
    let view = $state.raw<JoinView>({ stage: "setup" });
    let ready = $state(false);
    let progress = $state("");
    const busy = $derived(Boolean(progress));
    let error = $state("");
    let signedIn = $state(false);
    let client: OidcClient | undefined;

    async function run(message: string, operation: () => Promise<void>) {
        if (busy) return;
        progress = message;
        error = "";
        try {
            await operation();
        } catch (cause) {
            error = cause instanceof Error ? cause.message : "Join could not continue.";
        } finally {
            progress = "";
        }
    }

    function remember(next: JoinView) {
        if (next.stage === "approved") {
            client?.clearStoredTokenResponse();
            signedIn = false;
            clearNodeSetupCode("join", code);
            code = "";
        }
        if (next.stage !== "setup") sessionStorage.setItem(storageKey, JSON.stringify({ helper, view: next }));
        view = next;
    }

    async function signInClient(intent: JoinIntent) {
        return joinClient(intent, new URL(resolve("/setup/join"), location.origin).href);
    }

    async function resumeSignIn(intent: JoinIntent, callback: boolean) {
        if (intent.installation) return;
        signedIn = false;
        try {
            client = await signInClient(intent);
            if (callback) await client.handleSigninCallback();
            if (client.getStoredTokenResponse()?.access_token) {
                await client.getVerifiedIdentity();
                signedIn = true;
            }
        } catch {
            client?.clearStoredTokenResponse();
            throw new Error("Sign-in could not be verified against this Installation. Sign in again.");
        } finally {
            if (callback) replaceState(resolve("/setup/join"), {});
        }
    }

    onMount(() => {
        if (location.protocol !== "https:") {
            error = "Open Management over HTTPS to join an Installation.";
            return;
        }
        code = nodeSetupCode("join");
        usingHandoff = Boolean(code);
        ready = true;
        void run("Checking Join status…", async () => {
            const raw = sessionStorage.getItem(storageKey);
            const saved = raw ? JSON.parse(raw) as { helper: string; view: JoinView } : undefined;
            helper = node ?? saved?.helper ?? "";
            if (!helper) return;
            const current = await joinStatus(helper);
            if (current.stage === "approved") {
                remember(current);
                return;
            }
            if (saved?.helper !== helper || (saved.view.stage !== "prepared" && saved.view.stage !== "pending")) return;
            const params = new URLSearchParams(location.search);
            view = saved.view;
            await resumeSignIn(view.intent, params.has("code") || params.has("error"));
        });
    });

    async function prepare() {
        await run("Preparing Join…", async () => {
            const action = node
                ? { action: "prepare_unified" as const, installation: installation.trim().replace(/\/$/, ""), name: input.name, address: node }
                : { action: "prepare" as const, intent: $state.snapshot(input) };
            remember(await joinAction(helper, code, action));
        });
    }

    async function resume() {
        await run("Resuming Join…", async () => {
            const current = await joinStatus(helper);
            const next = current.stage === "approved" ? current : await joinAction(helper, code, { action: "resume" });
            remember(next);
            if (next.stage === "prepared" || next.stage === "pending") await resumeSignIn(next.intent, false);
        });
    }

    async function signIn() {
        if (view.stage !== "prepared" && view.stage !== "pending") return;
        const { intent } = view;
        await run("Signing in to the Installation…", async () => {
            if (intent.installation) {
                if (!trusted) return;
                try {
                    client = await signInForUnifiedJoin(intent, location.href, username, password);
                    signedIn = true;
                } catch (cause) {
                    const reason = cause instanceof Error ? cause.message : "Sign-in failed.";
                    throw new Error(`${reason} Verify the Installation and administrator credentials before you sign in again.`);
                } finally {
                    password = "";
                }
                return;
            }
            if (!node) code = "";
            try {
                client = await signInClient(intent);
                await client.signin();
            } catch {
                throw new Error("Cannot start sign-in. Check the Installation URL and connection, then try again.");
            }
        });
    }

    async function pair(action: "request" | "approve") {
        await run(action === "request" ? "Requesting pairing…" : "Approving this Device…", async () => {
            if (!client || !signedIn) return;
            let accessToken: string;
            try {
                accessToken = await client.getAccessToken();
            } catch {
                signedIn = false;
                throw new Error("Your Installation session expired. Sign in again.");
            }
            const request = action === "request" && trusted && view.stage === "prepared" && view.intent.installation
                ? { action, accessToken, trustedInstallation: view.intent.installation }
                : { action, accessToken };
            remember(await joinAction(helper, code, request));
        });
    }
</script>

<Page width="narrow">
    <PageHeader title="Join an existing Installation" />
    <Card>
        {#if progress}<Alert tone="info">{progress}</Alert>{/if}
        {#if error}<Alert tone="danger">{error}</Alert>{/if}
        {#if view.stage === "approved"}
            <Alert tone="success">This Node joined as a Device.</Alert>
            <dl>
                <dt>Device record ID</dt><dd><code>{view.deviceId}</code></dd>
                <dt>Endpoint public key</dt><dd><code class="break-all">{view.publicKey}</code></dd>
            </dl>
            <p>Approval does not grant Resource access or select Resources.</p>
        {:else if ready}
            <form onsubmit={(event) => { event.preventDefault(); if (view.stage === "setup") void prepare(); }}>
                {#if !node}<FormField label="Local join helper">
                    {#snippet children({ id })}
                        <Input {id} type="url" bind:value={helper} disabled={busy || view.stage !== "setup"} />
                    {/snippet}
                </FormField>{/if}
                {#if !usingHandoff}
                    <FormField label={node ? "Node setup code" : "Local setup code"}>
                        {#snippet children({ id })}
                            <Input {id} type="password" bind:value={code} disabled={busy} autocomplete="off" />
                        {/snippet}
                    </FormField>
                {:else if error}
                    <Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => { clearNodeSetupCode("join", code); code = ""; usingHandoff = false; }}>Enter Node setup code</Button>
                {/if}
                {#if view.stage === "setup"}
                    {#if node}
                        <p>Add this Node as an Installation Device. This is not Sync Server sign-in or Direct browser sync.</p>
                        <FormField label="Existing Node URL">
                            {#snippet children({ id })}
                                <Input {id} type="url" bind:value={installation} disabled={busy} />
                            {/snippet}
                        </FormField>
                    {/if}
                    {#each (node ? fields.filter(([key]) => key === "name") : fields) as [key, label] (key)}
                        <FormField {label}>
                            {#snippet children({ id })}
                                <Input {id} bind:value={input[key]} disabled={busy} />
                            {/snippet}
                        </FormField>
                    {/each}
                    <Button variant="default" size="md" type="submit" disabled={busy}>Prepare join</Button>
                {:else}
                    <p>Selected Installation: <strong class="break-all">{view.intent.installation ?? view.intent.issuer}</strong></p>
                    {#if view.stage === "pending"}
                        <Alert tone="info">Pairing is pending. Verify the Device keys before approval.</Alert>
                        <dl>
                            <dt>Joining Device</dt><dd>{view.intent.name}</dd>
                            <dt>Device record ID</dt><dd><code>{view.deviceId}</code></dd>
                            <dt>Endpoint public key</dt><dd><code class="break-all">{view.publicKey}</code></dd>
                            <dt>Accepting Device public key</dt><dd><code class="break-all">{view.intent.acceptingPublicKey}</code></dd>
                        </dl>
                    {/if}
                    {#if signedIn}
                        <p>Signed in to the Installation.</p>
                        {#if view.stage === "prepared"}
                            <Button variant="default" size="md" type="button" disabled={busy} onclick={() => pair("request")}>Request pairing</Button>
                        {:else}
                            <Button variant="default" size="md" type="button" disabled={busy} onclick={() => pair("approve")}>Approve this Device</Button>
                        {/if}
                    {:else}
                        {#if view.intent.installation}
                            <p>Accepting Device public key: <code class="break-all">{view.intent.acceptingPublicKey}</code></p>
                            <label><input type="checkbox" bind:checked={trusted} disabled={busy} /> I trust this Installation.</label>
                            {#if trusted}
                                <FormField label="Installation administrator">
                                    {#snippet children({ id })}
                                        <Input {id} bind:value={username} autocomplete="username" disabled={busy} />
                                    {/snippet}
                                </FormField>
                                <FormField label="Administrator password">
                                    {#snippet children({ id })}
                                        <Input {id} type="password" bind:value={password} autocomplete="current-password" disabled={busy} />
                                    {/snippet}
                                </FormField>
                            {/if}
                        {/if}
                        <Button variant="default" size="md" type="button" disabled={busy || Boolean(view.intent.installation && (!trusted || !username || !password))} onclick={signIn}>Sign in to Installation</Button>
                    {/if}
                {/if}
                <Button variant="secondary" size="md" type="button" disabled={busy || !helper} onclick={resume}>Resume join</Button>
            </form>
        {/if}
    </Card>
</Page>
