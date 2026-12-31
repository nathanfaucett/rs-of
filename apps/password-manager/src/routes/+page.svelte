<script lang="ts">
import { Eye, EyeOff, Lock, WandSparkles } from "@lucide/svelte";
import { Alert, Button, buttonVariants, Card, FormField, focusFirstInvalid, Input, Page, PageHeader } from "@ofsdk/ui";
import { isRedirect } from "@sveltejs/kit";
import { onMount } from "svelte";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { application } from "$lib/auth/application.svelte";
import { vaultStateModule } from "$lib/shared/state/vault.svelte";
import SharedVaultInvites from "$lib/vault/components/SharedVaultInvites.svelte";
import { generatePassword } from "$lib/vault/secrets/generate-password";
import { ACCOUNT_PASSWORD_CONFLICT, MINIMUM_MASTER_PASSWORD_LENGTH } from "$lib/vault/session";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
import type { VaultIdentity } from "$lib/vault/vault";

let password = $state("");
let mismatch = $state(false);
let confirmation = $state("");
let showPassword = $state(false);
let showConfirmation = $state(false);
let name = $state("");
let error = $state("");
let busy = $state(false);
let unlocked = $state(false);
let sessionVaults = $state<VaultIdentity[]>([]);
let creating = $state<"local" | "account">();
const view = $derived(vaultStateModule.state);
const switching = $derived(page.url.searchParams.has("switch") && vaultStateModule.canSwitchVaults());
const setupPending = $derived(
    view.status === "setup" && application.isAuthenticated && application.accountRestore !== "ready"
);
const title = $derived(creating && vaultStateModule.profileUnlocked ? "Create vault" : switching ? "Switch vault"
    : view.status === "locked" ? "Unlock Password Manager"
    : view.status === "setup" && !setupPending ? "Create master password"
    : "Password Manager");
const vaults = $derived(
    (view.status === "select-vault" ? view.vaults : sessionVaults).filter((identity) =>
        vaultStateModule.canOpenVault(identity) &&
        (!vaultStateModule.accountConflict || (identity.subject ?? LOCAL_IDENTITY_SUBJECT) === LOCAL_IDENTITY_SUBJECT)
    )
);

// Only the page that unlocked opens the vault, and only before the User chooses.
const opensOnlyVault = $derived(
    unlocked && view.status === "select-vault" && vaults.length === 1 &&
    !vaultStateModule.accountConflict && application.inviteWaiting === false &&
    application.vaultListFinal(view.vaults)
);

$effect(() => {
    if (opensOnlyVault && !busy) void run(openOnlyVault, "Could not open the vault.");
});

onMount(() => {
    if (switching) {
        void refreshSwitchList();
        return vaultStateModule.subscribeToCommits(() => void refreshSwitchList());
    }
    if (vaultStateModule.canSwitchVaults()) void vaultStateModule.lockVault();
    else void vaultStateModule.init();
    return undefined;
});

async function refreshSwitchList() {
    if (!switching) return;
    try {
        sessionVaults = await vaultStateModule.refreshVaults();
    } catch (cause) {
        error = cause instanceof Error ? cause.message : "Failed to load vaults.";
    }
}

async function run(action: () => Promise<void>, failure: string) {
    if (busy) return;
    error = "";
    busy = true;
    try {
        await action();
    } catch (cause) {
        if (isRedirect(cause)) throw cause;
        error = cause instanceof Error ? cause.message : failure;
    } finally {
        busy = false;
    }
}

async function openOnlyVault() {
    try {
        await vaultStateModule.openOnlyVault();
    } finally {
        unlocked = false;
    }
}

function selectVault(identity: VaultIdentity) {
    unlocked = false;
    void run(() => vaultStateModule.selectVault(identity), "Could not open the vault.");
}

function submitPassword(setup: boolean, form: HTMLFormElement) {
    mismatch = setup && password !== confirmation;
    if (mismatch) {
        error = "";
        void focusFirstInvalid(form);
        return;
    }
    void run(async () => {
        if (setup) await vaultStateModule.setupMasterPassword(password);
        else {
            await vaultStateModule.unlockProfile(password);
            unlocked = true;
        }
        password = confirmation = "";
        showPassword = showConfirmation = false;
    }, setup ? "Could not create the master password." : "Could not unlock Password Manager.");
}

function submitVault() {
    void run(async () => {
        if (creating === "account") await application.createAccountVault(name);
        else {
            await vaultStateModule.createVault(name);
            void application.refreshVaultSync();
        }
        creating = undefined;
        name = "";
    }, "Could not create the vault.");
}

function startCreation(kind: "local" | "account") {
    error = "";
    name = "";
    unlocked = false;
    creating = kind;
}

function generateMasterPassword() {
    password = confirmation = generatePassword();
    showPassword = true;
}
</script>

<svelte:head><title>{title === "Password Manager" ? title : `${title} | Password Manager`}</title></svelte:head>

{#snippet passwordInput(id: string, label: string, setup: boolean, confirm: boolean)}
    <FormField {id} {label} issues={confirm && mismatch ? [{ message: "The passwords do not match." }] : []} description={setup && !confirm ? `Use at least ${MINIMUM_MASTER_PASSWORD_LENGTH} characters.` : undefined} required>
        {#snippet children(control)}
            {@const visible = confirm ? showConfirmation : showPassword}
            <div class="flex gap-2">
                {#if confirm}
                    <Input {...control} bind:value={confirmation} type={visible ? "text" : "password"} autocomplete="new-password" disabled={busy} class="flex-1" />
                {:else}
                    <Input {...control} {@attach (element) => element.focus()} bind:value={password} minlength={setup ? MINIMUM_MASTER_PASSWORD_LENGTH : undefined} type={visible ? "text" : "password"} autocomplete={setup ? "new-password" : "current-password"} disabled={busy} class="flex-1" />
                {/if}
                <Button
                    variant="ghost" size="md" class="self-end" type="button" disabled={busy}
                    aria-label={`${visible ? "Hide" : "Show"} ${confirm ? "confirmation password" : "master password"}`}
                    aria-pressed={visible}
                    onclick={() => { if (confirm) showConfirmation = !showConfirmation; else showPassword = !showPassword; }}>
                    {#if visible}<EyeOff class="size-5" />{:else}<Eye class="size-5" />{/if}
                </Button>
            </div>
        {/snippet}
    </FormField>
{/snippet}

<a href="#main-content" class="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-lg focus:bg-card focus:p-3">Skip to content</a>
<main id="main-content" tabindex="-1" class="min-h-0 grow overflow-auto px-2 py-6 sm:py-10">
    <Page width="narrow">
        {#if view.status === "loading"}
            <p role="status">Loading…</p>
        {:else if view.status === "error"}
            <Alert tone="danger" title="Error">{view.message}</Alert>
            <Button variant="secondary" type="button" onclick={vaultStateModule.showVaultSelector}>Try again</Button>
        {:else if view.status !== "unlocked" || switching}
            {#if !switching}
                <span class="grid size-12 place-items-center rounded-xl bg-primary text-primary-foreground"><Lock class="size-6" aria-hidden="true" /></span>
            {/if}
            <PageHeader
                title={title}
                description={view.status === "setup" && !setupPending ? "Use one master password to unlock your vaults. Keep it safe. It cannot be reset." : undefined}
            />
            {#if application.logoutError}<Alert tone="danger">{application.logoutError}</Alert>{/if}
            {#if error}<Alert tone="danger">{error}</Alert>{/if}
            {#if vaultStateModule.accountConflict && error !== ACCOUNT_PASSWORD_CONFLICT}
                <Alert tone="danger">{ACCOUNT_PASSWORD_CONFLICT}</Alert>
            {/if}
            {#if application.isAuthenticated}
                {#if application.accountRestore === "ready"}
                    <p role="status" aria-label="Account vaults ready">Account vaults ready.</p>
                {:else if application.accountRestore === "checking"}
                    <p role="status">Restoring account vaults…</p>
                {:else}
                    <Alert tone="danger">Could not restore the account identity. Cached vaults remain available.</Alert>
                    <Button variant="secondary" type="button" onclick={() => void application.restoreAccountVaults()}>Retry account restore</Button>
                {/if}
            {/if}
            {#if (view.status === "setup" && !setupPending) || view.status === "locked"}
                {@const setup = view.status === "setup"}
                <Card>
                    <form class="flex flex-col gap-4" oninput={() => mismatch = false} onsubmit={(event) => { event.preventDefault(); submitPassword(setup, event.currentTarget); }}>
                        {@render passwordInput("password", "Master password", setup, false)}
                        {#if setup}
                            {@render passwordInput("confirm", "Confirm master password", true, true)}
                        {/if}
                        <div class="flex flex-wrap gap-2">
                            {#if setup}
                                <Button variant="secondary" class="flex items-center gap-2" type="button" disabled={busy} onclick={generateMasterPassword}>
                                    <WandSparkles class="size-4" aria-hidden="true" /> Generate password
                                </Button>
                            {/if}
                            <Button variant="default" type="submit" disabled={busy}>
                                {setup ? (busy ? "Creating…" : "Create master password") : (busy ? "Unlocking…" : "Unlock")}
                            </Button>
                        </div>
                    </form>
                </Card>
            {:else if opensOnlyVault}
                <p role="status">Opening vault…</p>
            {:else if view.status === "select-vault" || switching}
                {#if !switching && application.inviteWaiting}
                    <Alert tone="info" title="Shared vault">Another User shared a vault with you. Open an account vault, then use Switch vault to accept it.</Alert>
                {/if}
                {#if creating}
                    <Card title={creating === "account" ? "Create an account vault" : "Create a local vault"}>
                        <form class="flex flex-col gap-4" onsubmit={(event) => { event.preventDefault(); submitVault(); }}>
                            <FormField id="vault-name" label="Vault name" description="This name is visible to your Sync Server if you sync." required>
                                {#snippet children(control)}
                                    <Input {...control} {@attach (element) => element.focus()} bind:value={name} type="text" disabled={busy} />
                                {/snippet}
                            </FormField>
                            <div class="flex flex-wrap gap-2">
                                <Button variant="secondary" type="button" disabled={busy} onclick={() => { creating = undefined; error = ""; }}>Cancel</Button>
                                <Button variant="default" type="submit" disabled={busy}>{busy ? "Creating…" : "Create vault"}</Button>
                            </div>
                        </form>
                    </Card>
                {:else}
                    <Card title="Your vaults">
                        <div class="grid gap-3">
                            {#each vaults as identity (`${identity.databaseName}:${identity.id}`)}
                                <Button
                                    variant="secondary" type="button" class="h-auto min-h-10 justify-start whitespace-normal break-all text-left"
                                    disabled={busy}
                                    onclick={() => selectVault(identity)}>
                                    {identity.label}
                                    {#if vaults.some((other) => other.id !== identity.id && other.label === identity.label)}
                                        <span class="text-xs text-muted-foreground">ID: {identity.id}</span>
                                    {/if}
                                </Button>
                            {/each}
                            <div class="flex flex-wrap gap-2">
                                <Button variant="default" type="button" disabled={busy} onclick={() => startCreation("local")}>Create new vault</Button>
                                {#if application.isAuthenticated}
                                    <Button variant="secondary" type="button" disabled={busy || application.accountRestore !== "ready" || vaultStateModule.accountConflict} onclick={() => startCreation("account")}>Create account vault</Button>
                                {/if}
                                <Button variant="secondary" type="button" onclick={() => void vaultStateModule.lockVault()}>Lock vault</Button>
                            </div>
                        </div>
                    </Card>
                    {#if switching && application.isAuthenticated && vaultStateModule.vaultData?.subject !== LOCAL_IDENTITY_SUBJECT}
                        <SharedVaultInvites />
                    {/if}
                {/if}
            {/if}
            {#if !switching && (!creating || !vaultStateModule.profileUnlocked)}
                <div><a class={buttonVariants({ variant: "secondary", size: "md" })} href={resolve("/settings")}>Sync and device settings</a></div>
            {/if}
        {/if}
    </Page>
</main>
