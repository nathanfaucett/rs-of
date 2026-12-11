<script lang="ts">
import { Eye, EyeOff } from "@lucide/svelte";
import { Alert, Button, Card, Field, Input, Page, PageHeader } from "@ofsdk/ui";

import { isRedirect } from "@sveltejs/kit";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import ChainTrustBackup from "$lib/vault/components/ChainTrustBackup.svelte";
import DirectSync from "$lib/vault/components/DirectSync.svelte";
import SyncStatus from "$lib/vault/components/SyncStatus.svelte";
import RestoreBackup from "$lib/vault/RestoreBackup.svelte";
import type { VaultIdentity } from "$lib/vault/vault";

// biome-ignore lint/complexity/useLiteralKeys: Vite exposes this flag via an index signature.
const directSyncEnabled = import.meta.env["VITE_DIRECT_VAULT_SYNC"] === "1";
const minimumPasswordLength = 8;
let password = $state("");
let confirmPassword = $state("");
let showPassword = $state(false);
let vaultName = $state("");
let error = $state("");
let busy = $state(false);
let notice = $state("");
let signingOut = $state(false);

onMount(() => {
    if (vaultStateModule.state.status === "unlocked") {
        void vaultStateModule.lockVault();
    } else {
        void vaultStateModule.init();
    }
});

async function signOut() {
    if (signingOut) return;
    signingOut = true;
    error = "";
    try {
        await application.signout();
    } finally {
        signingOut = false;
    }
}

async function createVault() {
    if (busy) return;
    error = "";
    if (!vaultName.trim()) {
        error = "Vault name is required.";
        return;
    }
    if (!password) {
        error = "Password is required.";
        return;
    }
    if (password !== confirmPassword) {
        error = "Passwords do not match.";
        return;
    }
    if (password.length < minimumPasswordLength) {
        error = `Password must be at least ${minimumPasswordLength} characters.`;
        return;
    }
    busy = true;
    const pwd = password;
    try {
        await vaultStateModule.createVault(pwd, vaultName.trim());
        password = "";
        confirmPassword = "";
        vaultName = "";
    } catch (cause) {
        if (isRedirect(cause)) throw cause;
        const recovery = "Check browser storage and free space. Return to the selector to recover an interrupted registration before retrying. Do not clear browser data.";
        error = `${cause instanceof Error ? cause.message : "Failed to create vault."} ${recovery}`;
    } finally {
        busy = false;
    }
}

async function unlockVault() {
    error = "";
    if (busy || vaultStateModule.state.status !== "unlock-vault") return;
    if (!password) {
        error = "Password is required.";
        return;
    }
    busy = true;
    const pwd = password;
    try {
        await vaultStateModule.unlockExistingVault(pwd, vaultStateModule.state.identity);
        password = "";
    } catch (cause) {
        if (isRedirect(cause)) throw cause;
        error = cause instanceof Error ? cause.message : "Failed to unlock vault. Wrong password?";
    } finally {
        busy = false;
    }
}

function selectVault(identity: VaultIdentity) {
    showPassword = false;
    notice = "";
    error = "";
    password = "";
    vaultStateModule.state = { status: "unlock-vault", identity };
}

function showCreateVault() {
    error = "";
    password = "";
    confirmPassword = "";
    vaultName = "";
    vaultStateModule.state = { status: "create-vault" };
}

async function restored(identity: VaultIdentity) {
    await vaultStateModule.showVaultSelector();
    notice = `Restore verified. ID: ${identity.id}. Unlock the vault and check the data before discarding the backup.`;
}
const title = $derived(vaultStateModule.state.status === "create-vault" ? "Create vault | Password Manager"
    : vaultStateModule.state.status === "unlock-vault" ? "Unlock vault | Password Manager"
    : vaultStateModule.state.status === "restore-vault" ? "Restore vault | Password Manager"
    : "Password Manager");
</script>

<svelte:head><title>{title}</title></svelte:head>

<div class="flex min-h-0 grow items-start justify-center overflow-auto p-6">
    {#if vaultStateModule.state.status === "loading"}
        <Page width="narrow">
            <p role="status">Loading…</p>
        </Page>
    {:else if vaultStateModule.state.status === "select-vault"}
        <Page width="narrow">
            <PageHeader
                title="Password Manager"
                description="Select a vault to unlock, or create a new one."
            />
            {#if notice}<p role="status">{notice}</p>{/if}
            {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>
            {:else if error}<Alert tone="danger">{error}</Alert>{/if}
            <Card>
                <div class="flex flex-col gap-4">
                    {#if application.logoutError}
                        <Button variant="secondary" size="md" type="button" disabled={signingOut} onclick={signOut}>Retry sign-out</Button>
                    {:else if !application.isAuthenticated}
                        <a class="btn btn-secondary btn-md" href={resolve("/login")}>Sign in to sync</a>
                        {#if directSyncEnabled}<DirectSync />{/if}
                    {:else}
                        <SyncStatus />
                        {#if directSyncEnabled}<ChainTrustBackup />{/if}
                        <Button variant="secondary" size="md" type="button" disabled={signingOut} onclick={signOut}>Sign out</Button>
                    {/if}
                    <Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => { notice = ""; vaultStateModule.state = { status: "restore-vault" }; }}>Restore encrypted backup</Button>
                    {#if vaultStateModule.state.vaults.length > 0}
                        <div class="flex flex-col gap-2">
                            <p class="text-sm font-medium text-muted-foreground">Existing vaults</p>
                            {#each vaultStateModule.state.vaults as identity (identity.id)}
                                <Button variant="secondary" size="md" class="flex-col items-start gap-0.5 whitespace-normal text-left" type="button" disabled={busy} onclick={() => selectVault(identity)}>
                                    <span class="vault-name">{identity.label}</span>
                                    <span class="block break-all text-xs">ID: {identity.id}</span>
                                </Button>
                            {/each}
                        </div>
                        <hr class="my-2" />
                    {/if}
                    <Button variant="primary" size="md" type="button" disabled={busy} onclick={showCreateVault}>Create new vault</Button>
                </div>
            </Card>
        </Page>
    {:else if vaultStateModule.state.status === "restore-vault"}
        <Page width="narrow">
            <RestoreBackup onrestored={restored} oncancel={() => void vaultStateModule.showVaultSelector()} />
        </Page>
    {:else if vaultStateModule.state.status === "create-vault"}
        <Page width="narrow">
            <PageHeader
                title="Create your vault"
                description="Your passwords are stored locally, encrypted with your master password. No account or server needed."
            />
            <Card>
                <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void createVault(); }}>
                    {#if error}
                        <Alert tone="danger">{error}</Alert>
                    {/if}
                    <Field id="vault-name" label="Vault name" required>
                        {#snippet children(control)}
                            <Input
                                {...control}
                                {@attach (element) => element.focus()}
                                bind:value={vaultName}
                                type="text"
                                placeholder="e.g., Personal, Work, Family"
                                disabled={busy}
                            />
                        {/snippet}
                    </Field>
                    <Field id="password" label="Master password" description={`Use at least ${minimumPasswordLength} characters.`} required>
                        {#snippet children(control)}
                            <Input
                                {...control}
                                bind:value={password}
                                type="password"
                                autocomplete="new-password"
                                disabled={busy}
                            />
                        {/snippet}
                    </Field>
                    <Field id="confirm" label="Confirm password" required>
                        {#snippet children(control)}
                            <Input
                                {...control}
                                bind:value={confirmPassword}
                                type="password"
                                autocomplete="new-password"
                                disabled={busy}
                            />
                        {/snippet}
                    </Field>
                    <div class="flex gap-2">
                        <Button variant="secondary" size="md" type="button" disabled={busy} onclick={vaultStateModule.showVaultSelector}>
                            Cancel
                        </Button>
                        <Button variant="primary" size="md" type="submit" disabled={busy}>
                            {busy ? "Creating…" : "Create vault"}
                        </Button>
                    </div>
                </form>
            </Card>
        </Page>
    {:else if vaultStateModule.state.status === "unlock-vault"}
        <Page width="narrow">
            <PageHeader
                title="Unlock vault: {vaultStateModule.state.identity.label}"
                description="Vault ID: {vaultStateModule.state.identity.id}. Enter your master password to access your passwords."
            />
            <Card>
                <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void unlockVault(); }}>
                    {#if error}
                        <Alert tone="danger">{error}</Alert>
                    {/if}
                    <Field id="password" label="Master password" required>
                        {#snippet children(control)}
                            <div class="flex gap-2">
                                <Input
                                    {...control}
                                    {@attach (element) => element.focus()}
                                    bind:value={password}
                                    type={showPassword ? "text" : "password"}
                                    disabled={busy}
                                    autocomplete="current-password"
                                    class="flex-1"
                                />
                                <Button variant="ghost" size="md" class="self-end" type="button" onclick={() => showPassword = !showPassword} aria-label={showPassword ? "Hide master password" : "Show master password"} aria-pressed={showPassword} disabled={busy}>
                                    {#if showPassword}
                                        <EyeOff class="w-5 h-5" />
                                    {:else}
                                        <Eye class="w-5 h-5" />
                                    {/if}
                                </Button>
                            </div>
                        {/snippet}
                    </Field>
                    <div class="flex gap-2">
                        <Button variant="secondary" size="md" type="button" disabled={busy} onclick={vaultStateModule.showVaultSelector}>
                            Back
                        </Button>
                        <Button variant="primary" size="md" type="submit" disabled={busy}>
                            {busy ? "Unlocking…" : "Unlock"}
                        </Button>
                    </div>
                </form>
            </Card>
        </Page>
    {:else if vaultStateModule.state.status === "error"}
        <Page width="narrow">
            <Alert tone="danger" title="Error">{vaultStateModule.state.message}</Alert>
            <div class="mt-4">
                <Button variant="secondary" size="md" type="button" onclick={vaultStateModule.showVaultSelector}>Try again</Button>
            </div>
        </Page>
    {/if}
</div>
