<script lang="ts">
import { Eye, EyeOff, Vault, WandSparkles } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, FormField, Input, Page, PageHeader } from "@ofsdk/ui";

import { isRedirect } from "@sveltejs/kit";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import { application } from "$lib/auth/application.svelte";
import PopupView from "$lib/extension/PopupView.svelte";
import { isExtension } from "$lib/shared/runtime";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import SharedVaultInvites from "$lib/vault/components/SharedVaultInvites.svelte";
import RestoreBackup from "$lib/vault/RestoreBackup.svelte";
import { generatePassword } from "$lib/vault/secrets/generate-password";
import type { VaultIdentity } from "$lib/vault/vault";

const isPopup = $derived(isExtension && new URLSearchParams(location.search).has("popup"));

const minimumPasswordLength = 8;
let password = $state("");
let confirmPassword = $state("");
let showPassword = $state(false);
let vaultName = $state("");
let error = $state("");
let busy = $state(false);
let notice = $state("");

onMount(() => {
    if (vaultStateModule.state.status === "unlocked") {
        if (isPopup) return;
        void vaultStateModule.lockVault();
    } else {
        void vaultStateModule.init();
    }
});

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
        void application.refreshVaultSync();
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
    showPassword = false;
    vaultStateModule.state = { status: "unlock-vault", identity };
}

function generateMasterPassword() {
    const generated = generatePassword();
    password = generated;
    confirmPassword = generated;
    showPassword = true;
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
    void application.refreshVaultSync();
    notice = `Restore verified. ID: ${identity.id}. Unlock the vault and check the data before discarding the backup.`;
}
const title = $derived(vaultStateModule.state.status === "create-vault" ? "Create vault | Password Manager"
    : vaultStateModule.state.status === "unlock-vault" ? "Unlock vault | Password Manager"
    : vaultStateModule.state.status === "restore-vault" ? "Restore vault | Password Manager"
    : "Password Manager");
</script>

<svelte:head><title>{title}</title></svelte:head>

{#if isPopup}
    <PopupView />
{:else}
    <main class="min-h-0 grow overflow-auto px-2 py-6 sm:py-10">
    {#if vaultStateModule.state.status === "loading"}
        <Page width="narrow">
            <p role="status">Loading…</p>
        </Page>
    {:else if vaultStateModule.state.status === "select-vault"}
        <Page width="narrow">
            <span class="grid size-12 place-items-center rounded-xl bg-primary text-primary-foreground"><Vault class="size-6" aria-hidden="true" /></span>
            <PageHeader title="Password Manager" description="Keep your passwords and private notes in an encrypted vault. No account is required." />
            {#if notice}<p role="status">{notice}</p>{/if}
            {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>
            {:else if error}<Alert tone="danger">{error}</Alert>{/if}
            <Card title="Your vaults" description={vaultStateModule.state.vaults.length ? "Select a vault to unlock its contents." : "No vaults in this browser yet. Create one to get started."}>
                <div class="grid gap-3">
                    {#each vaultStateModule.state.vaults as identity (identity.id)}
                        <Button variant="secondary" class="h-auto min-h-10 justify-start whitespace-normal break-all text-left" type="button" disabled={busy} onclick={() => selectVault(identity)}>
                            {identity.label}
                            {#if vaultStateModule.state.vaults.some((other) => other.id !== identity.id && other.label === identity.label)}
                                <span class="text-xs text-muted-foreground">ID: {identity.id}</span>
                            {/if}
                        </Button>
                    {/each}
                    <div><Button variant="primary" type="button" disabled={busy} onclick={showCreateVault}>Create new vault</Button></div>
                </div>
            </Card>
            {#if application.isAuthenticated}<SharedVaultInvites />{/if}
            <Card title="Restore & sync" description="Restore from an encrypted file, or set up sync in Settings. A Sync Server or a device Room brings your vault to this browser.">
                <div class="grid gap-3">
                    {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
                    <Button variant="secondary" size="md" type="button" disabled={busy} onclick={() => { notice = ""; vaultStateModule.state = { status: "restore-vault" }; }}>Restore encrypted backup</Button>
                    <a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/settings")}>Sync and device settings</a>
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
                description="Your passwords are stored locally, encrypted with your master password. Keep your master password safe. It cannot be reset, and an encrypted backup still needs it."
            />
            <Card>
                <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); void createVault(); }}>
                    {#if error}
                        <Alert tone="danger">{error}</Alert>
                    {/if}
                    <FormField id="vault-name" label="Vault name" description="This name is not encrypted. It is visible while locked and to your Sync Server if you sync." required>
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
                    </FormField>
                    <FormField id="password" label="Master password" description={`Use at least ${minimumPasswordLength} characters.`} required>
                        {#snippet children(control)}
                            <div class="flex gap-2">
                                <Input
                                    {...control}
                                    bind:value={password}
                                    type={showPassword ? "text" : "password"}
                                    autocomplete="new-password"
                                    disabled={busy}
                                    class="flex-1"
                                />
                                <Button
                                    variant="ghost"
                                    size="md"
                                    class="self-end"
                                    type="button"
                                    onclick={() => (showPassword = !showPassword)}
                                    aria-label={showPassword ? "Hide master password" : "Show master password"}
                                    aria-pressed={showPassword}
                                    disabled={busy}
                                >
                                    {#if showPassword}<EyeOff class="w-5 h-5" />{:else}<Eye class="w-5 h-5" />{/if}
                                </Button>
                            </div>
                        {/snippet}
                    </FormField>
                    <FormField id="confirm" label="Confirm password" required>
                        {#snippet children(control)}
                            <div class="flex gap-2">
                                <Input
                                    {...control}
                                    bind:value={confirmPassword}
                                    type={showPassword ? "text" : "password"}
                                    autocomplete="new-password"
                                    disabled={busy}
                                    class="flex-1"
                                />
                                <Button
                                    variant="ghost"
                                    size="md"
                                    class="self-end"
                                    type="button"
                                    onclick={() => (showPassword = !showPassword)}
                                    aria-label={showPassword ? "Hide master password" : "Show master password"}
                                    aria-pressed={showPassword}
                                    disabled={busy}
                                >
                                    {#if showPassword}<EyeOff class="w-5 h-5" />{:else}<Eye class="w-5 h-5" />{/if}
                                </Button>
                            </div>
                        {/snippet}
                    </FormField>
                    <div class="flex flex-wrap gap-2">
                        <Button variant="secondary" size="md" class="flex items-center gap-2" type="button" disabled={busy} onclick={generateMasterPassword}>
                            <WandSparkles class="size-4" aria-hidden="true" />
                            Generate password
                        </Button>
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
                    <FormField id="password" label="Master password" required>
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
                    </FormField>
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
    </main>
{/if}
